//! Run with: cargo run --example cad_pair -- target
use rconcrete_dwg::{
    cad::{self, Format, Label, Writer},
    Limits,
};
use std::f64::consts::FRAC_PI_2;
fn main() -> Result<(), String> {
    let out = std::env::args_os()
        .nth(1)
        .map(std::path::PathBuf::from)
        .ok_or("Pass an output directory")?;
    let mut w = Writer::default();
    w.add_line("Оси", 2, [0., -50., 2.], [0., 200., 5.])?;
    w.add_circle("Отверстия", 4, [100., 50., 0.], 12.5)?;
    w.add_arc("Контур", 3, [200., 50., 0.], 50., -FRAC_PI_2, FRAC_PI_2)?;
    w.add_polyline(
        "Контур",
        3,
        vec![
            [0., 0., 0.],
            [200., 0., 1.],
            [200., 100., 0.],
            [0., 100., 0.],
        ],
        true,
        0.,
    )?;
    let mut label = Label::new([50., 90., 0.], 2.5, r"Плита 1\PОтм. -0,500");
    label.line_spacing_factor = 1.1351943045117567;
    label.exact_spacing = true;
    w.add_mtext("Надписи", 7, label)?;
    for (fmt, file) in [
        (Format::Dwg, "example-plan.dwg"),
        (Format::Dxf, "example-plan.dxf"),
    ] {
        let bytes = w.write(fmt)?;
        let d = cad::read(&bytes, &Limits::default()).map_err(|e| e.to_string())?;
        let n = d
            .modelspace_instances(&Limits::default())
            .map_err(|e| e.to_string())?
            .len();
        println!("{file}: {n} objects, {} bytes", bytes.len());
        std::fs::write(out.join(file), bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}
