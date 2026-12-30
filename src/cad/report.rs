use crate::{attributes::Attributes, Drawing, EntitySpace};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DxfEncoding {
    Utf8,
    Windows1251,
    #[default]
    Windows1252,
}
impl DxfEncoding {
    pub fn code_page(self) -> u16 {
        match self {
            Self::Utf8 => 65001,
            Self::Windows1251 => 29,
            Self::Windows1252 => 30,
        }
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct ReadOptions {
    /// Override even an explicit DXF declaration. DWG is unaffected.
    pub encoding: Option<DxfEncoding>,
    /// Used for undeclared input when UTF-8 is invalid, or for legacy ACADVER alone.
    pub fallback_encoding: DxfEncoding,
    /// Require group 90 even when all vertex pairs are present.
    pub strict_vertex_count: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodingSource {
    Forced,
    Bom,
    Version,
    Header,
    ValidUtf8,
    Fallback,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticKind {
    SkippedEntity,
    SkippedProperty,
    SkippedObject,
    RecoveredVertexCount,
    RecoveredSeqend,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Warning,
    DataLoss,
}
#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub kind: DiagnosticKind,
    pub severity: Severity,
    pub entity_type: String,
    /// Original handle only. Never a generated identifier.
    pub handle: Option<u64>,
    pub owner_handle: Option<u64>,
    pub block_name: Option<Arc<str>>,
    /// OwnedBy identifies a block definition in the drawing.
    pub space: Option<EntitySpace>,
    pub layer: Option<String>,
    pub reason: String,
}
#[derive(Debug)]
pub struct DxfReport {
    pub code_page: u16,
    pub encoding_source: EncodingSource,
    pub diagnostics: Vec<Diagnostic>,
    pub attributes: Attributes,
}
impl DxfReport {
    pub fn used_fallback(&self) -> bool {
        self.encoding_source == EncodingSource::Fallback
    }
}
#[derive(Debug)]
pub struct ReadReport {
    pub drawing: Drawing,
    pub dxf: Option<DxfReport>,
}
