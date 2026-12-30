//! cargo run --example metadata -- target/sample
use rconcrete_dwg::{
    cad::{read_document, Format, Writer},
    metadata::{Tag, Value::*},
    Limits,
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args_os()
        .nth(1)
        .map(std::path::PathBuf::from)
        .ok_or("Pass output directory")?;
    std::fs::create_dir_all(&dir)?;
    let mut w = Writer::default();
    let block = w.begin_block("Деталь", [1., 2., 0.])?;
    w.add_line("0", 7, [1., 2., 0.], [8., 3., 1.])?;
    w.end_block()?;
    let placed = w.add_insert("Детали", 5, block, [10., 20., 30.], 0.5, [2., 3., 1.])?;
    let point = w.add_point("Метки", 2, [1., 2., 3.])?;
    for (format, suffix) in [(Format::Dwg, "dwg"), (Format::Dxf, "dxf")] {
        std::fs::write(dir.join(format!("plain.{suffix}")), w.write(format)?)?;
    }
    w.register_app("DEMO_ALPHA")?;
    w.register_app("DEMO_BETA")?;
    w.set_xdata(
        point,
        "DEMO_ALPHA",
        vec![
            Tag(1000, Text("Привет".into())),
            Tag(1002, Text("{".into())),
            Tag(1070, I16(-2)),
            Tag(1070, I16(3)),
            Tag(1002, Text("}".into())),
            Tag(1004, Binary(vec![0, 14, 255])),
            Tag(1005, Ref(placed)),
            Tag(1010, Point([1., 2., 3.])),
        ],
    )?;
    w.set_xdata(
        point,
        "DEMO_BETA",
        vec![Tag(1040, Real(0.5)), Tag(1071, I32(-50000))],
    )?;
    let dict = w.ensure_dictionary(None, &["DESIGN", "PARTS"])?;
    w.put_xrecord(
        dict,
        "info",
        vec![
            Tag(1, Text("Запись".into())),
            Tag(1, Text("B".into())),
            Tag(330, Ref(point)),
            Tag(10, Point([1., 2., 3.])),
            Tag(90, I32(45)),
            Tag(310, Binary(vec![255, 0])),
        ],
    )?;
    let ext = w.ensure_dictionary(Some(placed), &[])?;
    w.put_xrecord(ext, "data", vec![Tag(40, Real(1.25))])?;
    for (format, suffix) in [(Format::Dwg, "dwg"), (Format::Dxf, "dxf")] {
        let out = w.write_with_map(format)?;
        std::fs::write(dir.join(format!("sample.{suffix}")), &out.bytes)?;
        let doc = read_document(&out.bytes, &Limits::default())?;
        println!("{format:?}: {:?}, {} points", out.handles, doc.points.len());
        for target in [Format::Dwg, Format::Dxf] {
            let result = doc.write_with_map(target)?;
            println!("{format:?} -> {target:?}: {} bytes", result.bytes.len());
        }
    }
    Ok(())
}
