mod support;

use rconcrete_dwg::{
    cad::{self, Format},
    metadata::Metadata,
    ErrorKind, Limits,
};
use std::collections::BTreeSet;

fn from_dxf(file: &str, id: u64) -> Vec<(String, u64)> {
    let records = support::records_file(file);
    let r = records
        .iter()
        .find(|r| r.kind == "DICTIONARY" && r.handle() == id)
        .unwrap();
    let mut pairs = Vec::new();
    for pair in r.fields.windows(2) {
        if let [(3, k), (350 | 360, h)] = pair {
            pairs.push((k.clone(), u64::from_str_radix(h, 16).unwrap()));
        }
    }
    pairs
}

fn check_sparse(file: &str, m: &Metadata) -> bool {
    match file {
        "Arc-2018.dwg"
        | "circle-2018.dwg"
        | "Line-2018.dwg"
        | "Polygon-2018.dwg"
        | "Polyline-2018.dwg"
        | "PolyLine3D-2018.dwg" => {
            let d = &m.dictionaries[&0x110];
            assert_eq!(d.owner, 0x98);
            assert_eq!(d.entries, [("FBXASSET".to_string(), 0x18a)], "{file}");
            assert!(m
                .diagnostics
                .iter()
                .any(|s| s.contains("DICTIONARY 110: 4 of 5")));
            // The paired DXF contains four more objects. No paired DXF is
            // distributed for PolyLine3D-2018. PolyLine3D.dxf is R2000.
            if file != "PolyLine3D-2018.dwg" {
                let dxf = if file == "Line-2018.dwg" {
                    "Line.dxf".to_owned()
                } else {
                    file.replace(".dwg", ".dxf")
                };
                let entries = from_dxf(&dxf, 0x110);
                assert_eq!(entries.len(), 5);
                assert!(entries.contains(&d.entries[0]));
            }
        }
        "PolyLine2D.dwg" => {
            let root = m.root.unwrap();
            assert_eq!(root, 12);
            let d = &m.dictionaries[&root];
            assert_eq!(d.entries.len(), 18);
            assert_eq!(
                d.entries[15],
                ("ACDBHEADERROUNDTRIPXREC".to_string(), 0x370)
            );
            assert_eq!(d.entries[17], ("ACDB_RECOMPOSE_DATA".to_string(), 0x3ce));
            assert_eq!(m.entry(root, "MCS_STREAM_DICT"), Some(0x34e));
            let nested = &m.dictionaries[&0x34e];
            assert_eq!(nested.owner, root);
            assert_eq!(nested.entries.len(), 3);
            // The two files differ in ordering and some root handles.
            for (key, id) in from_dxf("PolyLine2D.dxf", 0x34e) {
                assert_eq!(m.entry(0x34e, &key), Some(id));
            }
            assert!(m
                .diagnostics
                .iter()
                .any(|s| s.contains("DICTIONARY C: 2 of 20")));
            assert!(m
                .diagnostics
                .iter()
                .any(|s| s.contains("DICTIONARY 34E: 3 of 6")));
        }
        _ => return false,
    }
    true
}

#[test]
#[ignore = "requires the public DWG/DXF corpus from fetch_fixtures.py"]
fn corpus_both_read_modes() {
    // Use the locked list plus both derived samples. Never depend on any
    // unrelated files that may coexist in the fixture directory.
    let names: BTreeSet<_> = include_str!("../fixtures.lock.json")
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("\"name\": \"")?
                .split_once('"')
                .map(|(name, _)| name)
        })
        .filter(|s| s.ends_with(".dwg") || s.ends_with(".dxf"))
        .chain(["Cyrillic-2000.dwg", "Text-escape-2000.dwg"])
        .collect();
    let limits = Limits::default();
    let mut counts = [0usize; 4];
    for file in names {
        let bytes = std::fs::read(support::path(file)).unwrap();
        let geometry = cad::read(&bytes, &limits);
        let document = cad::read_document(&bytes, &limits);
        if file == "Line-2004.dwg" {
            assert!(geometry.is_err_and(|e| e.kind == ErrorKind::UnsupportedVersion));
            assert!(document.is_err_and(|e| e.kind == ErrorKind::UnsupportedVersion));
            counts[2] += 1;
            continue;
        }
        let a = geometry.unwrap_or_else(|e| panic!("{file} geometry: {e}"));
        let b = document.unwrap_or_else(|e| panic!("{file} metadata: {e}"));
        if matches!(
            file,
            "example_2000.dxf" | "example-2007.dxf" | "example-2018.dxf"
        ) {
            let report = cad::read_with_options(&bytes, &limits, &Default::default())
                .unwrap()
                .dxf
                .unwrap();
            let attrs = &report.attributes;
            assert_eq!(attrs.definitions.len(), 3);
            assert_eq!(attrs.values.len(), 2);
            let links = rconcrete_dwg::attributes::associate(&a, attrs, &limits).unwrap();
            let value = &attrs.values[links[&0x190][0]];
            assert_eq!(value.text.info.handle, 0x192);
            assert_eq!(value.tag.as_ascii(), Some("ETIKEDO"));
            assert!(a.texts.iter().any(|t| t.info.handle == 0x192));
            assert_eq!(a.texts, b.texts);
        }
        let m = b.metadata.as_ref().unwrap();
        if check_sparse(file, m) {
            for format in [Format::Dwg, Format::Dxf] {
                assert!(b.preflight(format).iter().any(|s| s.contains("0x20")));
                assert!(b.write_with_map(format).is_err());
            }
            counts[3] += 1;
        }
        assert!(a.metadata.is_none());
        assert_eq!(a.version, b.version);
        assert_eq!(a.object_count, b.object_count);
        assert_eq!(a.lines.len(), b.lines.len());
        assert_eq!(a.layers.len(), b.layers.len());
        assert_eq!(a.blocks.len(), b.blocks.len());
        counts[usize::from(file.ends_with(".dxf"))] += 1;
    }
    assert_eq!(counts, [39, 13, 1, 7]);
}
