//! Convert a fresh FEM external-editor DXF and validate the resulting DWG.
use rconcrete_dwg::{read_drawing, write_dwg_from_dxf, Limits};
use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [source, target] = args.as_slice() else {
        return Err("usage: write_dwg plan.dxf plan.dwg".into());
    };
    let bytes = write_dwg_from_dxf(&std::fs::read(source)?)?;
    let drawing = read_drawing(&bytes, &Limits::default())?;
    std::fs::File::create_new(target)?.write_all(&bytes)?;
    println!(
        "{} polylines, {} inserts, {} layers, {} bytes",
        drawing.polylines.len(),
        drawing.inserts.len(),
        drawing.layers.len(),
        bytes.len()
    );
    Ok(())
}
