//! Format-neutral entry points. Both readers return the existing Drawing.
//! A writer builds new model geometry, not an in-place update of arbitrary CAD files.
mod dxf;
pub use crate::writer::{DimensionPictures, DimensionSpec, DwgWriter as Writer, Label};
pub use crate::{
    styles::DimStyle,
    text_style::{TextStyle, TrueType},
};
use crate::{Drawing, Error, ErrorKind, Limits, Result};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Dwg,
    Dxf,
}

pub fn detect(bytes: &[u8]) -> Result<Format> {
    if bytes.starts_with(b"AC10") {
        crate::detect_version(bytes)?;
        return Ok(Format::Dwg);
    }
    if bytes.starts_with(b"AutoCAD Binary DXF") {
        return Err(Error::new(ErrorKind::UnsupportedFeature, 0, "binary DXF"));
    }
    let raw = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut iter = raw.split(|&v| v == b'\n');
    while let Some(code) = iter.next() {
        if code.trim_ascii().is_empty() {
            continue;
        }
        let value = iter.next().unwrap_or_default();
        if code.trim_ascii() == b"999" {
            continue;
        }
        if code.trim_ascii() == b"0" && value.trim_ascii().eq_ignore_ascii_case(b"SECTION") {
            return Ok(Format::Dxf);
        }
        break;
    }
    Err(Error::new(
        ErrorKind::InvalidEncoding,
        0,
        "expected DWG or text DXF",
    ))
}
pub fn read(bytes: &[u8], limits: &Limits) -> Result<Drawing> {
    if bytes.len() > limits.max_file_bytes {
        return Err(Error::new(ErrorKind::LimitExceeded, 0, "input file size"));
    }
    match detect(bytes)? {
        Format::Dwg => crate::read_drawing(bytes, limits),
        Format::Dxf => dxf::read(bytes, limits),
    }
}
