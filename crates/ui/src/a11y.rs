//! Nomi accessibili per i controlli disegnati a mano (letti da Assistente vocale/NVDA via AccessKit).
//!
//! I widget standard di egui (Button, Label, TextEdit...) si descrivono da soli; quelli allocati con
//! `allocate_exact_size`/`interact` e dipinti col `Painter` no: senza queste chiamate lo screen
//! reader legge solo "pulsante" senza nome.

use egui::{Response, Role, WidgetInfo};

/// Pulsante con nome (icone, pillole, voci di menu dipinte).
pub fn button(resp: &Response, label: &str) {
    let enabled = resp.enabled();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
}

/// Interruttore acceso/spento.
pub fn toggle(resp: &Response, label: &str, on: bool) {
    let enabled = resp.enabled();
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, on, label));
}

/// Opzione di un gruppo a scelta singola (controllo segmentato, campioni colore, schede).
pub fn choice(resp: &Response, label: &str, selected: bool) {
    let enabled = resp.enabled();
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, selected, label));
}

#[cfg(test)]
mod tests {
    #[test]
    fn hand_drawn_controls_expose_names() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut seen = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let (_, r) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
            super::button(&r, "Indietro");
            let (_, r) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
            super::toggle(&r, "Blocca tracker", true);
        });
        out.textures_delta.clear(); // nessun renderer nel test
        let update = out
            .platform_output
            .accesskit_update
            .expect("albero accesskit");
        for (_, node) in &update.nodes {
            if let Some(l) = node.label() {
                seen.push(l.to_string());
            }
        }
        assert!(seen.iter().any(|s| s == "Indietro"), "{seen:?}");
        assert!(seen.iter().any(|s| s == "Blocca tracker"), "{seen:?}");
    }
}
