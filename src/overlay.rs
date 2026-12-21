use wasm_bindgen::JsCast;
use web_sys as web;

fn dialog_el(document: &web::Document) -> Option<web::HtmlDialogElement> {
    document
        .get_element_by_id("start-overlay")?
        .dyn_into::<web::HtmlDialogElement>()
        .ok()
}

#[inline]
pub fn show(document: &web::Document) {
    if let Some(dialog) = dialog_el(document) {
        if !dialog.open() {
            _ = dialog.show_modal();
        }
    }
}

#[inline]
pub fn hide(document: &web::Document) {
    if let Some(dialog) = dialog_el(document) {
        if dialog.open() {
            dialog.close();
        }
    }
}

#[inline]
pub fn is_hidden(document: &web::Document) -> bool {
    dialog_el(document).map(|d| !d.open()).unwrap_or(true)
}

#[inline]
pub fn toggle(document: &web::Document) {
    if is_hidden(document) {
        show(document);
    } else {
        hide(document);
    }
}

/// Update the hint overlay with current engine state
pub fn update_hint(document: &web::Document, detune_cents: f32, bpm: f32, scale_name: &str) {
    if let Some(el) = document.get_element_by_id("hint-overlay") {
        let detune_text = if detune_cents.abs() < 0.1 {
            "Detune: 0¢".to_string()
        } else {
            let sign = if detune_cents > 0.0 { "+" } else { "" };
            format!("Detune: {}{:.0}¢", sign, detune_cents)
        };

        let bpm_text = format!("BPM: {:.0}", bpm);
        let scale_text = format!("Scale: {}", scale_name);

        let hint_html = format!(
            "<div style='color: #cfe7ff; font: 13px system-ui; background: rgba(10, 14, 24, 0.8); padding: 8px 12px; border-radius: 6px; border: 1px solid rgba(80, 110, 150, 0.35);'>{} • {} • {}</div>",
            detune_text, bpm_text, scale_text
        );

        el.set_inner_html(&hint_html);
    }
}

/// Show the hint overlay
pub fn show_hint(document: &web::Document) {
    if let Some(el) = document.get_element_by_id("hint-overlay") {
        el.set_attribute("style", "").ok();
    }
}
