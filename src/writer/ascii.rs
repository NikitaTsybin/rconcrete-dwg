//! Text DXF AC1015 from the same model-space objects as the binary writer.
//! This is separate from the tagged Mini FEM exchange protocol.
use super::{cp1251, DwgWriter, Result, Shape};
use std::fmt::Display;
#[derive(Default)]
pub(super) struct Out(Vec<u8>);
impl Out {
    pub(super) fn pair(&mut self, code: u16, value: impl Display) {
        // All variable strings go through string() or encoded() instead.
        use std::io::Write;
        write!(&mut self.0, "{code}\r\n{value}\r\n").expect("Vec write");
    }
    fn encoded(&mut self, code: u16, s: &[u8]) {
        self.0.extend_from_slice(format!("{code}\r\n").as_bytes());
        self.0.extend_from_slice(s);
        self.0.extend_from_slice(b"\r\n");
    }
    pub(super) fn string(&mut self, code: u16, s: &str) -> Result<()> {
        self.encoded(code, &cp1251(s)?);
        Ok(())
    }
    pub(super) fn point(&mut self, c: u16, a: [f64; 3]) {
        for (i, x) in a.into_iter().enumerate() {
            self.pair(c + 10 * i as u16, x)
        }
    }
    fn head(&mut self, name: &str, id: usize, owner: usize) {
        self.pair(0, name);
        self.pair(5, format_args!("{id:X}"));
        self.pair(330, format_args!("{owner:X}"));
    }
    pub(super) fn table(&mut self, name: &str, id: usize, n: usize) {
        self.pair(0, "TABLE");
        self.pair(2, name);
        self.pair(5, format_args!("{id:X}"));
        self.pair(330, 0);
        self.pair(100, "AcDbSymbolTable");
        self.pair(70, n);
    }
    pub(super) fn symbol(
        &mut self,
        kind: &str,
        id: usize,
        owner: usize,
        class: &str,
        name: &str,
    ) -> Result<()> {
        self.head(kind, id, owner);
        self.pair(100, "AcDbSymbolTableRecord");
        self.pair(100, class);
        self.string(2, name)
    }
}
const SPACES: [(usize, &str); 2] = [(23, "*Model_Space"), (27, "*Paper_Space")];
pub(super) fn encode(w: &DwgWriter) -> Result<Vec<u8>> {
    let ext = w.bounds.ok_or("Cannot write an empty drawing")?;
    let first = w.catalog.first_layer() + w.layers.len();
    let (pictures, next) = w.pictures();
    let mut d = Out::default();
    d.pair(0, "SECTION");
    d.pair(2, "HEADER");
    d.pair(9, "$ACADVER");
    d.pair(1, "AC1015");
    d.pair(9, "$DWGCODEPAGE");
    d.pair(3, "ANSI_1251");
    d.pair(9, "$HANDSEED");
    d.pair(5, format_args!("{:X}", next));
    d.pair(9, "$INSUNITS");
    d.pair(70, 4);
    d.pair(9, "$EXTMIN");
    d.point(10, [ext[0], ext[1], ext[2]]);
    d.pair(9, "$EXTMAX");
    d.point(10, [ext[3], ext[4], ext[5]]);
    d.pair(0, "ENDSEC");
    d.pair(0, "SECTION");
    d.pair(2, "TABLES");
    d.table("VPORT", 8, 0);
    d.pair(0, "ENDTAB");
    d.table("LTYPE", 5, 3);
    for (id, name) in [(36, "ByBlock"), (37, "ByLayer"), (38, "Continuous")] {
        d.symbol("LTYPE", id, 5, "AcDbLinetypeTableRecord", name)?;
        d.pair(70, 0);
        d.pair(3, "");
        d.pair(72, 65);
        d.pair(73, 0);
        d.pair(40, 0);
    }
    d.pair(0, "ENDTAB");
    d.table("LAYER", 1, w.layers.len() + 1);
    let layers = w
        .layers
        .values()
        .enumerate()
        .map(|(i, (l, c))| (i + w.catalog.first_layer(), l.as_str(), c.as_str()));
    for (id, name, aci) in std::iter::once((39, "0", "7")).chain(layers) {
        d.symbol("LAYER", id, 1, "AcDbLayerTableRecord", name)?;
        d.pair(70, 0);
        d.pair(62, aci);
        d.pair(6, "Continuous");
        d.pair(390, "13");
    }
    d.pair(0, "ENDTAB");
    w.catalog.text_table(&mut d)?;
    d.table("VIEW", 6, 0);
    d.pair(0, "ENDTAB");
    d.table("UCS", 7, 0);
    d.pair(0, "ENDTAB");
    let apps = w.catalog.apps();
    d.table("APPID", 3, 1 + apps.len());
    for (id, name) in std::iter::once((42, "ACAD")).chain(apps) {
        d.symbol("APPID", id as usize, 3, "AcDbRegAppTableRecord", name)?;
        d.pair(70, 0);
    }
    d.pair(0, "ENDTAB");
    w.catalog.dim_table(&mut d, !pictures.is_empty())?;
    d.table(
        "BLOCK_RECORD",
        9,
        2 + pictures.len() + w.catalog.arrows.len(),
    );
    let defs = pictures
        .iter()
        .map(|(i, p)| (*i, p.name.as_str(), p.picture.as_slice()))
        .chain(w.catalog.arrow_shapes());
    for (id, name, _) in defs.clone() {
        d.symbol("BLOCK_RECORD", id, 9, "AcDbBlockTableRecord", name)?;
    }
    for (id, name) in SPACES {
        d.symbol("BLOCK_RECORD", id, 9, "AcDbBlockTableRecord", name)?;
    }
    d.pair(0, "ENDTAB");
    d.pair(0, "ENDSEC");
    d.pair(0, "SECTION");
    d.pair(2, "BLOCKS");
    let blocks = SPACES
        .into_iter()
        .map(|(i, n)| (i, n, None))
        .chain(defs.map(|(i, n, p)| (i, n, Some(p))));
    for (id, name, pic) in blocks {
        d.head("BLOCK", id + 1, id);
        d.pair(100, "AcDbEntity");
        d.pair(8, 0);
        d.pair(100, "AcDbBlockBegin");
        d.pair(2, name);
        d.pair(70, u8::from(name.starts_with("*D")));
        d.point(10, [0.; 3]);
        d.pair(3, name);
        d.pair(1, "");
        if let Some(dim) = pic {
            for (i, shape) in dim.iter().enumerate() {
                emit(&mut d, shape, id + 3 + i, id, "0")?;
            }
        }
        d.head("ENDBLK", id + 2, id);
        d.pair(100, "AcDbEntity");
        d.pair(8, 0);
        d.pair(100, "AcDbBlockEnd");
    }
    d.pair(0, "ENDSEC");
    d.pair(0, "SECTION");
    d.pair(2, "ENTITIES");
    for (i, (layer, shape)) in w.items.iter().enumerate() {
        emit(&mut d, shape, first + i, 23, layer)?;
    }
    d.pair(0, "ENDSEC");
    d.pair(0, "SECTION");
    d.pair(2, "OBJECTS");
    d.head("DICTIONARY", 10, 0);
    d.pair(100, "AcDbDictionary");
    d.pair(281, 1);
    d.pair(3, "ACAD_PLOTSTYLENAME");
    d.pair(350, "12");
    d.head("ACDBDICTIONARYWDFLT", 18, 10);
    d.pair(100, "AcDbDictionary");
    d.pair(281, 1);
    d.pair(3, "Normal");
    d.pair(350, "13");
    d.pair(100, "AcDbDictionaryWithDefault");
    d.pair(340, "13");
    d.head("ACDBPLACEHOLDER", 19, 18);
    d.pair(0, "ENDSEC");
    d.pair(0, "EOF");
    Ok(d.0)
}

fn emit(d: &mut Out, shape: &Shape, id: usize, owner: usize, layer: &str) -> Result<()> {
    d.head(shape.kind(), id, owner);
    d.pair(100, "AcDbEntity");
    d.string(8, layer)?;
    if owner != 23 {
        d.pair(62, 0);
    }
    match shape {
        Shape::Dim(dim) => dim.dxf(d)?,
        Shape::Hatch(h) => super::hatch::Sink::Dxf(d).emit(h)?,
        Shape::Path {
            vertices,
            closed,
            z,
        } => {
            d.pair(100, "AcDbPolyline");
            d.pair(90, vertices.len());
            d.pair(70, u8::from(*closed));
            d.pair(38, z);
            for [x, y, b] in vertices {
                d.pair(10, x);
                d.pair(20, y);
                if *b != 0. {
                    d.pair(42, b)
                }
            }
        }
        Shape::Line(a, b) => {
            d.pair(100, "AcDbLine");
            d.point(10, *a);
            d.point(11, *b);
        }
        Shape::Round {
            center,
            radius,
            angles,
        } => {
            d.pair(100, "AcDbCircle");
            d.point(10, *center);
            d.pair(40, radius);
            if let Some([a, e]) = angles {
                d.pair(100, "AcDbArc");
                d.pair(50, a.to_degrees());
                d.pair(51, e.to_degrees());
            }
        }
        Shape::Label(t, style) => {
            d.pair(100, "AcDbMText");
            d.point(10, t.insertion);
            d.pair(40, t.height);
            d.pair(41, t.width);
            d.pair(71, t.attachment);
            d.pair(72, 1);
            let bytes = cp1251(&t.text)?;
            let mut chunks = bytes.chunks(250).peekable();
            while let Some(c) = chunks.next() {
                d.encoded(if chunks.peek().is_some() { 3 } else { 1 }, c)
            }
            d.string(7, &style.name)?;
            d.point(11, t.axis());
            d.pair(73, if t.exact_spacing { 2 } else { 1 });
            d.pair(44, t.line_spacing_factor);
        }
    }
    if d.0.len() > crate::Limits::default().max_file_bytes {
        return Err("DXF output exceeds size limit".into());
    }
    Ok(())
}
