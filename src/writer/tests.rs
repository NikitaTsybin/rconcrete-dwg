use super::write_dwg_from_dxf;
use crate::{r2000, read_drawing, Limits, Version};
use std::fmt::Write;

#[test]
fn standalone_polylines_include_arc_extrema_without_fem_metadata() {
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
    assert!(crate::read_fem_exchange(&bytes, &Limits::default()).is_err());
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

// Keep the exchange structure visible here, without external sample files.
fn plan(block: &str, model: &str, manifest: &str) -> String {
    format!("0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n9\n$EXTMIN\n10\n-1\n20\n0\n30\n0\n9\n$EXTMAX\n10\n90\n20\n42\n30\n3\n0\nENDSEC\n\
        0\nSECTION\n2\nTABLES\n0\nVPORT\n2\n*Active\n40\n200\n41\n1.5\n12\n40\n22\n20\n\
        0\nAPPID\n5\n1002\n2\nRCONCRETE_FEM\n0\nLAYER\n5\n1003\n2\nБалки\n62\n3\n290\n0\n\
        0\nBLOCK_RECORD\n5\n1004\n2\nRCF_COL_3\n0\nENDSEC\n\
        0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n5\n1005\n330\n1004\n8\n0\n2\nRCF_COL_3\n10\n0\n20\n0\n\
        {block}0\nENDBLK\n5\n1007\n330\n1004\n8\n0\n0\nENDSEC\n\
        0\nSECTION\n2\nENTITIES\n{model}0\nENDSEC\n\
        0\nSECTION\n2\nOBJECTS\n0\nXRECORD\n5\n1001\n330\nA\n{manifest}0\nENDSEC\n0\nEOF\n")
}
const TAG: &str = "1001\nRCONCRETE_FEM\n1000\n{\"project\":\"A\",\"id\":1}\n";
const BLOCK:&str="0\nLWPOLYLINE\n5\n1006\n330\n1004\n8\n0\n90\n4\n70\n1\n10\n-2\n20\n-3\n10\n2\n20\n-3\n10\n2\n20\n3\n10\n-2\n20\n3\n";
const POLY:&str="0\nLWPOLYLINE\n5\n1008\n330\n17\n8\nБалки\n90\n3\n70\n128\n38\n3\n10\n0\n20\n1\n42\n-0.25\n10\n10\n20\n5\n42\n0.15\n10\n10\n20\n21\n";

#[test]
fn exchange_preserves_geometry_ownership_and_metadata() {
    let mut model = format!("{POLY}{TAG}");
    model += &format!(
        "0\nINSERT\n5\n1009\n330\n17\n8\nБалки\n2\nRCF_COL_3\n10\n8\n20\n3\n50\n30\n{}",
        TAG.replace(":1}", ":2}")
    );
    model += &format!(
        "0\nPOINT\n5\n100A\n330\n17\n8\nБалки\n10\n24\n20\n19\n30\n2\n{}",
        TAG.replace(":1}", ":3}")
    );
    let src = plan(BLOCK, &model, "1\n{\"items\":\n1\n[]}\n");
    let bytes = write_dwg_from_dxf(src.as_bytes()).unwrap();
    let lim = Limits::default();
    let exchange = crate::read_fem_exchange(&bytes, &lim).unwrap();
    assert_eq!(exchange.manifest, r#"{"items":[]}"#);
    assert_eq!(exchange.tags.len(), 3);
    assert_eq!(exchange.tags[&0x1009], r#"{"project":"A","id":2}"#);
    assert_eq!(exchange.points[0].position, [24., 19., 2.]);
    assert_eq!(exchange.points[0].info.handle, 0x100a);
    let d = read_drawing(&bytes, &lim).unwrap();
    assert_eq!(d.version, Version::R2000);
    assert_eq!(d.header.units.insunits, 4);
    assert_eq!(d.header.model_extmin, [-1., 0., 0.]);
    assert_eq!(d.header.model_extmax, [90., 42., 3.]);
    assert_eq!(d.layers[&0x1003].name.to_utf8().unwrap(), "Балки");
    assert!(!d.layers[&0x1003].plotting());
    assert_eq!(d.blocks[&23].first_entity, Some(0x1008));
    assert_eq!(d.blocks[&23].last_entity, Some(0x100a));
    assert_eq!(d.blocks[&0x1004].insert_handles, [0x1009]);
    assert!(d.polylines[0].closed());
    let p = &d.polylines[1];
    assert!(!p.closed() && p.plinegen());
    assert_eq!(p.elevation, 3.);
    assert_eq!(p.vertices[0].bulge, -0.25);
    assert_eq!(p.vertices[1].bulge, 0.15);
    assert_eq!(p.vertices[2].point, [10., 21.]);
    assert_eq!(p.info.next_entity, Some(0x1009));
    assert_eq!(d.inserts[0].position, [8., 3., 0.]);
    assert!((d.inserts[0].rotation - std::f64::consts::FRAC_PI_6).abs() < 1e-12);
    let placed = d.modelspace_instances(&lim).unwrap();
    assert_eq!(placed.len(), 2);
    assert!(placed
        .iter()
        .any(|p| p.insert_path == [0x1009] && p.layer_handle == 0x1003));
    // The drawing facade deliberately skips POINT, XDATA and XRECORD. Check
    // those payloads separately through the bounded R2000 record reader.
    let objects = r2000::object_map(&bytes, &d.sections[2], &lim).unwrap();
    let body = |handle| {
        r2000::record(
            &bytes,
            *objects.iter().find(|o| o.handle == handle).unwrap(),
            &lim,
        )
        .unwrap()
    };
    let mut point = body(0x100a);
    assert_eq!(point.bit_short().unwrap(), 27);
    let mut c = crate::common::CommonEntity::begin(point, 0x100a, &lim).unwrap();
    for v in [24., 19., 2.] {
        assert_eq!(c.streams.data.bit_double().unwrap(), v);
    }
    let mut poly = body(0x1008);
    assert_eq!(poly.bit_short().unwrap(), 77);
    poly.u32_le().unwrap();
    assert_eq!(poly.handle().unwrap().value, 0x1008);
    let tag = br#"{"project":"A","id":1}"#;
    assert_eq!(poly.bit_short().unwrap() as usize, tag.len() + 4);
    assert_eq!(poly.handle().unwrap().value, 0x1002);
    for byte in [0, tag.len() as u8, 0, 29].iter().chain(tag) {
        assert_eq!(poly.byte().unwrap(), *byte);
    }
    let mut record = body(0x1001);
    assert_eq!(record.bit_short().unwrap(), 79);
    let mut s = crate::common::Streams::begin(record, 0x1001, &lim).unwrap();
    let r = &mut s.data;
    assert_eq!(r.bit_long().unwrap(), 0);
    let n = r.bit_long().unwrap();
    let start = r.position();
    for chunk in ["{\"items\":", "[]}"] {
        assert_eq!(r.u16_le().unwrap(), 1);
        assert_eq!(r.u16_le().unwrap() as usize, chunk.len());
        assert_eq!(r.byte().unwrap(), 29);
        for byte in chunk.bytes() {
            assert_eq!(r.byte().unwrap(), byte);
        }
    }
    assert_eq!(r.position() - start, 8 * n as usize);
    assert_eq!(r.bit_short().unwrap(), 1);
    s.data_finished().unwrap();
}

#[test]
fn long_manifest_multi_page_map_and_three_byte_handseed() {
    let mut model = String::new();
    for h in 0x10000..0x10400 {
        write!(model,"0\nPOINT\n5\n{h:X}\n330\n17\n8\nБалки\n10\n{h}\n20\n0\n1001\nRCONCRETE_FEM\n1000\n{{\"id\":{h}}}\n").unwrap();
    }
    let manifest = format!("1\n{}\n", "A".repeat(240)).repeat(300);
    let bytes = write_dwg_from_dxf(plan(BLOCK, &model, &manifest).as_bytes()).unwrap();
    let d = read_drawing(&bytes, &Limits::default()).unwrap();
    assert_eq!(d.skipped_object_types[&27], 1024);
    assert_eq!(d.blocks[&23].last_entity, Some(0x103ff));
    assert_eq!(d.header.model_extmax, [90., 42., 3.]);
    assert!(d.sections[2].size > 2048);
}

#[test]
fn empty_model_has_no_entities_or_dangling_links() {
    let src = plan(BLOCK, "", "1\n{}\n");
    let bytes = write_dwg_from_dxf(src.as_bytes()).unwrap();
    let lim = Limits::default();
    let d = read_drawing(&bytes, &lim).unwrap();
    assert!(d.modelspace_instances(&lim).unwrap().is_empty());
    assert_eq!(d.blocks[&23].first_entity, Some(0));
    assert_eq!(d.blocks[&23].last_entity, Some(0));
}

#[test]
fn rejects_unsupported_or_damaged_input() {
    let good = plan(BLOCK, &format!("{POLY}{TAG}"), "1\n{}\n");
    for invalid in [
        good.replace("1008", "1003"),
        good.replace("Балки", "📐"),
        good.replace("0.15", "NaN"),
        good.replace("RCF_COL_3\n10", "wrong\n10"),
        good.replace("LWPOLYLINE", "SPLINE"),
        good.replace(TAG, ""),
        good.replace("EOF", ""),
    ] {
        assert!(write_dwg_from_dxf(invalid.as_bytes()).is_err());
    }
}
