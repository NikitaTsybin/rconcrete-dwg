//! Format-neutral entry points. Both readers return the existing Drawing.
//! A writer builds new model geometry, not an in-place update of arbitrary CAD files.
pub(crate) mod dxf;
mod export;
pub use crate::writer::{DimensionPictures, DimensionSpec, DwgWriter as Writer, Export, Label};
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
mod report;
pub use report::*;

/// Read geometry with default DXF settings.
pub fn read(bytes: &[u8], limits: &Limits) -> Result<Drawing> {
    Ok(read_with_options(bytes, limits, &ReadOptions::default())?.drawing)
}

/// Read geometry plus user data. The ordinary read path does not decode user data.
pub fn read_document(bytes: &[u8], limits: &Limits) -> Result<Drawing> {
    Ok(read_document_with_options(bytes, limits, &ReadOptions::default())?.drawing)
}

pub fn read_with_options(
    bytes: &[u8],
    limits: &Limits,
    options: &ReadOptions,
) -> Result<ReadReport> {
    import(bytes, limits, options, false)
}
pub fn read_document_with_options(
    bytes: &[u8],
    limits: &Limits,
    options: &ReadOptions,
) -> Result<ReadReport> {
    import(bytes, limits, options, true)
}
fn import(
    bytes: &[u8],
    limits: &Limits,
    options: &ReadOptions,
    metadata: bool,
) -> Result<ReadReport> {
    if bytes.len() > limits.max_file_bytes {
        return Err(Error::new(ErrorKind::LimitExceeded, 0, "input file size"));
    }
    if detect(bytes)? == Format::Dxf {
        return dxf::read(bytes, limits, metadata, options);
    }
    let drawing = if metadata {
        dwg_document(bytes, limits)?
    } else {
        crate::read_drawing(bytes, limits)?
    };
    Ok(ReadReport { drawing, dxf: None })
}

fn dwg_document(bytes: &[u8], limits: &Limits) -> Result<Drawing> {
    let mut metadata = crate::metadata::Collector::default();
    let mut doc = if crate::detect_version(bytes)? == crate::Version::R2000 {
        crate::read_classic(bytes, limits, Some(&mut metadata), None)?
    } else {
        crate::modern_objects::read_modern(bytes, limits, true, Some(&mut metadata), None)?
            .into_drawing()?
    };
    doc.metadata = Some(metadata.finish(doc.version, limits, &doc.layers)?);
    Ok(doc)
}
