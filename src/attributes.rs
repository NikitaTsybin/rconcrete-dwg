//! Single-line attributes. ODA 5.4.1 §§20.4.3–20.4.5.
use crate::{
    annotations::{finish_strings, read_string, read_text_body},
    bits::BitReader,
    common::{resolved, CommonEntity},
    CadText, Error, ErrorKind, Limits, Result, Text, Version,
};
use std::collections::BTreeMap;
#[derive(Clone, Debug, PartialEq)]
pub struct Attribute {
    pub text: Text,
    pub version: Option<u8>,
    pub attribute_type: Option<u8>,
    pub tag: CadText,
    pub field_length: u16,
    pub flags: u8,
    pub lock_position: Option<bool>,
}
impl Attribute {
    pub fn invisible(&self) -> bool {
        self.flags & 1 != 0 || self.text.info.invisible
    }
    pub fn constant(&self) -> bool {
        self.flags & 2 != 0
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Definition {
    pub attribute: Attribute,
    pub version: Option<u8>,
    pub prompt: CadText,
}
pub(crate) enum Record {
    Value(Attribute),
    Definition(Definition),
}
pub(crate) fn read(
    mut c: CommonEntity<'_>,
    mut strings: Option<BitReader<'_>>,
    code_page: u16,
    version: Version,
    definition: bool,
) -> Result<Record> {
    let body = read_text_body(&mut c, &mut strings, code_page)?;
    let modern = matches!(version, Version::R2010 | Version::R2013 | Version::R2018);
    let attribute_version = if modern {
        Some(c.streams.data.byte()?)
    } else {
        None
    };
    let attribute_type = if version == Version::R2018 {
        Some(c.streams.data.byte()?)
    } else {
        None
    };
    if attribute_type.is_some_and(|value| value != 1) {
        return Err(c.streams.data.error(
            ErrorKind::UnsupportedFeature,
            "embedded/multiline attribute variant",
        ));
    }
    let tag = read_string(&mut c, &mut strings, code_page)?;
    tag.to_utf8()?;
    let field_length = c.streams.data.bit_short()?;
    let flags = c.streams.data.byte()?;
    let lock_position = if version != Version::R2000 {
        Some(c.streams.data.bit()?)
    } else {
        None
    };
    let definition_version = if definition && modern {
        Some(c.streams.data.byte()?)
    } else {
        None
    };
    let prompt = if definition {
        Some(read_string(&mut c, &mut strings, code_page)?)
    } else {
        None
    };
    if let Some(value) = &prompt {
        value.to_utf8()?;
    }
    finish_strings(&strings)?;
    let info = c.references()?;
    let style_handle = resolved(&mut c.streams.handles, info.handle)?;
    c.streams.handles_finished()?;
    let attribute = Attribute {
        text: body.finish(info, style_handle),
        version: attribute_version,
        attribute_type,
        tag,
        field_length,
        flags,
        lock_position,
    };
    Ok(if let Some(prompt) = prompt {
        Record::Definition(Definition {
            attribute,
            version: definition_version,
            prompt,
        })
    } else {
        Record::Value(attribute)
    })
}

#[derive(Clone, Debug, Default)]
pub struct Attributes {
    pub values: Vec<Attribute>,
    pub definitions: Vec<Definition>,
    pub unsupported: std::collections::BTreeSet<u64>,
}
/// Validate INSERT references and return indices in values, in attribute order.
pub fn associate(
    drawing: &crate::Drawing,
    attributes: &Attributes,
    limits: &Limits,
) -> Result<BTreeMap<u64, Vec<usize>>> {
    let invalid = |context| Error::new(ErrorKind::InvalidStructure, 0, context);
    let values: BTreeMap<_, _> = attributes
        .values
        .iter()
        .enumerate()
        .map(|(i, a)| (a.text.info.handle, i))
        .collect();
    if values.len() != attributes.values.len() {
        return Err(invalid("duplicate ATTRIB handle"));
    }
    let mut result = BTreeMap::new();
    let mut all = std::collections::BTreeSet::new();
    for insert in &drawing.inserts {
        let Some(references) = &insert.attributes else {
            continue;
        };
        let (handles, seqend) = match references {
            crate::AttributeReferences::Owned { handles, seqend } => {
                if handles.len() > limits.max_objects.saturating_sub(all.len()) {
                    return Err(Error::new(
                        ErrorKind::LimitExceeded,
                        0,
                        "owned attribute count",
                    ));
                }
                (handles.clone(), *seqend)
            }
            crate::AttributeReferences::Linked {
                first,
                last,
                seqend,
            } => {
                let mut handles = Vec::new();
                let mut seen = std::collections::BTreeSet::new();
                let mut next = *first;
                loop {
                    if handles.len() >= limits.max_objects {
                        return Err(Error::new(
                            ErrorKind::LimitExceeded,
                            0,
                            "linked attribute count",
                        ));
                    }
                    if !seen.insert(next) {
                        return Err(invalid("cyclic attribute links"));
                    }
                    let Some(index) = values.get(&next) else {
                        return Err(invalid("linked ATTRIB missing"));
                    };
                    handles.push(next);
                    if next == *last {
                        break;
                    }
                    let value = &attributes.values[*index];
                    next = value
                        .text
                        .info
                        .next_entity
                        .or_else(|| value.text.info.handle.checked_add(1))
                        .ok_or_else(|| invalid("attribute next handle overflow"))?;
                }
                (handles, *seqend)
            }
        };
        if handles.len() > limits.max_objects.saturating_sub(all.len()) {
            return Err(Error::new(
                ErrorKind::LimitExceeded,
                0,
                "aggregate attribute references",
            ));
        }
        let end = drawing
            .seqends
            .get(&seqend)
            .ok_or_else(|| invalid("attribute SEQEND missing"))?;
        if end.space != crate::EntitySpace::OwnedBy(insert.info.handle) {
            return Err(invalid("attribute SEQEND owner"));
        }
        let mut indices = Vec::new();
        for handle in handles {
            if !all.insert(handle) {
                return Err(invalid("duplicate owned ATTRIB reference"));
            }
            if attributes.unsupported.contains(&handle) {
                continue;
            }
            let index = *values
                .get(&handle)
                .ok_or_else(|| invalid("owned ATTRIB missing"))?;
            if attributes.values[index].text.info.space
                != crate::EntitySpace::OwnedBy(insert.info.handle)
            {
                return Err(invalid("ATTRIB owner differs from INSERT"));
            }
            indices.push(index);
        }
        result.insert(insert.info.handle, indices);
    }
    Ok(result)
}
