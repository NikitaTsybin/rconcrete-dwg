//! Same validation and drawing commands on native and in a local HTML preview.
use crate::Font;
use rconcrete_dwg::formatted::Format;
use serde_json::{json, Map};

// (family, bold, italic, [(unique key, visible run, height, width factor)])
type Request = (String, bool, bool, Vec<(String, String, f64, f64)>);

pub fn prepare_json(bytes: &[u8], request: &str) -> Result<String, String> {
    let font = Font::parse(bytes)?;
    if request.len() > 4 * 1024 * 1024 {
        return Err("Превышен размер запроса".into());
    }
    let requests: Vec<Request> =
        serde_json::from_str(request).map_err(|_| "Неверный список надписей")?;
    let mut matching = requests
        .into_iter()
        .filter(|(name, b, i, _)| font.matches(name, *b, *i));
    let Some((family, bold, italic, rows)) = matching.next() else {
        return Err(format!(
            "Гарнитура «{}» или её начертание не используются на листе",
            font.family()
        ));
    };
    if matching.next().is_some() || rows.is_empty() || rows.len() > 50000 {
        return Err("Неоднозначный или пустой набор надписей".into());
    }
    let prepared = font.prepare(rows.iter().flat_map(|r| r.1.chars()))?;
    let mut paths = Map::new();
    for (&c, g) in &prepared.glyphs {
        paths.insert(c.to_string(), json!([g.path, g.shift]));
    }
    let mut fmt = Format {
        family: family.as_str().into(),
        bold,
        italic,
        charset: None,
        height: 1.,
        width_factor: 1.,
        oblique: 0.,
        tracking: 1.,
        alignment: 0,
        underline: false,
        overline: false,
        strike: false,
        color: None,
    };
    let mut entries = Map::new();
    for (id, text, height, factor) in rows {
        fmt.height = height;
        fmt.width_factor = factor;
        let run = prepared.measure(&text, &fmt)?;
        let m = run.metrics;
        let width = match (m.ink, m.extra) {
            (Some([l, r]), Some([a, b])) => r.max(b) - l.min(a),
            (Some([l, r]), None) | (None, Some([l, r])) => r - l,
            (None, None) => 0.,
        };
        let row = json!({"pos":run.origins,"scale":run.scale,"width":width,"advance":m.advance});
        if entries.insert(id, row).is_some() {
            return Err("Повтор ключа фрагмента".into());
        }
    }
    Ok(json!({"family":family,"name":font.family(),"cap":prepared.cap,"paths":paths,"entries":entries}).to_string())
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn load_ttf(bytes: &[u8], request: &str) -> Result<String, wasm_bindgen::JsValue> {
    prepare_json(bytes, request).map_err(|e| wasm_bindgen::JsValue::from_str(&e))
}
