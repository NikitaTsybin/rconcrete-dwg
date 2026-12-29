//! Read an explicit, local font and a UTF-8 request. Output goes to stdout.
use rconcrete_dwg_ttf::{preview::prepare_json, MAX_BYTES};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let files: Vec<_> = std::env::args_os().skip(1).collect();
    if files.len() != 2 {
        return Err("Usage: preview FONT.ttf REQUEST.json".into());
    }
    if std::fs::metadata(&files[0])?.len() > MAX_BYTES as u64 {
        return Err("TTF too large".into());
    }
    let bytes = std::fs::read(&files[0])?;
    let text = std::fs::read_to_string(&files[1])?;
    println!("{}", prepare_json(&bytes, &text)?);
    Ok(())
}
