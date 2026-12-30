//! Ordered CAD tags. Object IDs are local to the document. Output handles are allocated at export.
use crate::{Error, ErrorKind, Limits, Result};
use std::collections::{BTreeMap, BTreeSet};
mod binary;
pub(crate) use binary::Collector;
pub type ObjectId = u64;
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Binary(Vec<u8>),
    I16(i16),
    I32(i32),
    I64(i64),
    Real(f64),
    Point([f64; 3]),
    /// Literal handle (groups 320..=329). Never resolved or renumbered.
    Handle(u64),
    /// Translatable reference to an object in this document.
    Ref(ObjectId),
    Bool(bool),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Tag(pub u16, pub Value);
#[derive(Debug, Clone, PartialEq)]
pub struct XData {
    pub app: String,
    pub tags: Vec<Tag>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct XRecord {
    pub owner: ObjectId,
    pub cloning: u16,
    pub tags: Vec<Tag>,
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dictionary {
    pub owner: ObjectId,
    pub hard: bool,
    pub cloning: u16,
    pub entries: Vec<(String, ObjectId)>,
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadata {
    pub applications: BTreeMap<ObjectId, String>,
    pub xdata: BTreeMap<ObjectId, Vec<XData>>,
    pub dictionaries: BTreeMap<ObjectId, Dictionary>,
    pub records: BTreeMap<ObjectId, XRecord>,
    pub root: Option<ObjectId>,
    pub extensions: BTreeMap<ObjectId, ObjectId>,
    pub diagnostics: Vec<String>,
    /// Unknown payloads are kept for inspection, never silently re-encoded.
    pub opaque: Vec<(ObjectId, String, Vec<u8>)>,
}
pub(crate) fn bad(msg: &'static str) -> Error {
    Error::new(ErrorKind::InvalidStructure, 0, msg)
}
pub(crate) fn unsupported(msg: &'static str) -> Error {
    Error::new(ErrorKind::UnsupportedFeature, 0, msg)
}
#[derive(PartialEq, Copy, Clone, Debug)]
pub enum Kind {
    Text,
    Binary,
    I16,
    I32,
    I64,
    Real,
    Point,
    Handle,
    Ref,
    Bool,
}
pub fn kind(c: u16, x: bool) -> Result<Kind> {
    use Kind::*;
    if x {
        return Ok(match c {
            1000 | 1002 | 1003 => Text,
            1005 => Ref,
            1004 => Binary,
            1010..=1013 => Point,
            1040..=1042 => Real,
            1070 => I16,
            1071 => I32,
            _ => return Err(unsupported("unsupported XDATA tag")),
        });
    }
    Ok(match c {
        1..=9 | 100 | 102 | 300..=309 | 410..=419 | 430..=439 | 470..=479 => Text,
        10..=18 | 110..=112 | 210..=213 => Point,
        38..=59 | 140..=149 | 460..=469 => Real,
        60..=79 | 170..=179 | 270..=289 | 370..=389 | 400..=409 => I16,
        90..=99 | 420..=429 | 440..=449 => I32,
        160..=169 => I64,
        290..=299 => Bool,
        310..=319 | 1004 => Binary,
        320..=329 => Handle,
        330..=369 | 390..=399 | 480..=481 => Ref,
        _ => return Err(unsupported("unsupported XRECORD tag")),
    })
}
pub(crate) fn validate(tags: &[Tag], x: bool) -> Result<()> {
    let mut nesting = 0usize;
    for Tag(c, v) in tags {
        let k = match v {
            Value::Text(t) => {
                if t.contains(['\n', '\r', '\0']) {
                    return Err(bad("embedded control in metadata string"));
                }
                if *c == 1002 {
                    match t.as_str() {
                        "{" => nesting += 1,
                        "}" if nesting > 0 => nesting -= 1,
                        _ => return Err(bad("unbalanced XDATA list")),
                    }
                }
                Kind::Text
            }
            Value::I16(n) if (280..=289).contains(c) && u8::try_from(*n).is_err() => {
                return Err(bad("XRECORD byte out of range"));
            }
            Value::I16(_) => Kind::I16,
            Value::I32(_) => Kind::I32,
            Value::I64(_) => Kind::I64,
            Value::Real(n) if n.is_finite() => Kind::Real,
            Value::Point(p) if p.iter().all(|n| n.is_finite()) => Kind::Point,
            Value::Bool(_) => Kind::Bool,
            Value::Binary(b) if b.len() <= 127 => Kind::Binary,
            Value::Handle(_) => Kind::Handle,
            Value::Ref(_) => Kind::Ref,
            _ => return Err(bad("invalid metadata value")),
        };
        if kind(*c, x)? != k {
            return Err(bad("metadata group/value mismatch"));
        }
    }
    if nesting != 0 {
        return Err(bad("unclosed XDATA list"));
    }
    Ok(())
}
/// Comparison key only. Keep the original spelling in tables and output.
pub(crate) fn name_key(name: &str) -> String {
    name.to_lowercase()
}
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    a == b || name_key(a) == name_key(b)
}

impl Metadata {
    pub fn entry(&self, dict: ObjectId, key: &str) -> Option<ObjectId> {
        self.dictionaries
            .get(&dict)?
            .entries
            .iter()
            .find(|(k, _)| same_name(k, key))
            .map(|(_, h)| *h)
    }
    pub fn record(&self, dict: ObjectId, path: &[&str]) -> Option<&XRecord> {
        let h = path.iter().try_fold(dict, |d, k| self.entry(d, k))?;
        self.records.get(&h)
    }
    pub fn xdata(&self, id: ObjectId, app: &str) -> Option<&[Tag]> {
        self.xdata
            .get(&id)?
            .iter()
            .find(|x| same_name(&x.app, app))
            .map(|x| x.tags.as_slice())
    }
    pub(crate) fn validate_graph(&mut self, limits: &Limits) -> Result<()> {
        let mut apps = BTreeSet::new();
        for app in self.applications.values() {
            if !apps.insert(name_key(app)) {
                return Err(bad("duplicate APPID name"));
            }
        }
        let mut linked = BTreeSet::new();
        let mut count = 0usize;
        for (&h, d) in &self.dictionaries {
            if d.owner == 0 {
                if self.root.replace(h).is_some_and(|r| r != h) {
                    return Err(bad("multiple root dictionaries"));
                }
            } else if !self.dictionaries.contains_key(&d.owner)
                && self.extensions.insert(d.owner, h).is_some_and(|r| r != h)
            {
                return Err(bad("duplicate extension dictionary"));
            }
            let mut keys = BTreeSet::new();
            for (key, to) in &d.entries {
                count += 1;
                if count > limits.max_objects {
                    return Err(Error::new(
                        ErrorKind::LimitExceeded,
                        0,
                        "dictionary entries",
                    ));
                }
                if !keys.insert(name_key(key)) {
                    return Err(bad("duplicate dictionary key"));
                }
                linked.insert(*to);
                if self.records.get(to).is_some_and(|x| x.owner != h)
                    || self.dictionaries.get(to).is_some_and(|x| x.owner != h)
                {
                    return Err(bad("dictionary owner mismatch"));
                }
            }
            let mut id = h;
            for depth in 0..=limits.max_block_depth {
                let Some(next) = self.dictionaries.get(&id) else {
                    break;
                };
                if next.owner == 0 {
                    break;
                }
                if next.owner == h || depth == limits.max_block_depth {
                    return Err(bad("dictionary cycle or depth"));
                }
                id = next.owner;
            }
        }
        for (&owner, &id) in &self.extensions {
            if self.dictionaries.get(&id).is_none_or(|d| d.owner != owner) {
                self.diagnostics.push(format!(
                    "Missing or mismatched extension DICTIONARY {id:X} on {owner:X}"
                ));
            }
        }
        for id in self.records.keys().filter(|id| !linked.contains(id)) {
            self.diagnostics
                .push(format!("XRECORD {id:X} missing from owner dictionary"));
        }
        for (&id, d) in &self.dictionaries {
            if self.dictionaries.contains_key(&d.owner) && !linked.contains(&id) {
                self.diagnostics.push(format!(
                    "DICTIONARY {id:X} missing from owner {:X}",
                    d.owner
                ));
            }
        }
        Ok(())
    }
}
