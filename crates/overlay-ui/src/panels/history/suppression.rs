//! **Mode suppression** de la fenêtre d'historique (2026-11-28, fonction volontairement cachée) :
//! Alt maintenu [`HOLD_SECONDS`] secondes l'active pour toute la fenêtre — Combats, Achats,
//! Échanges, Pactes ; jamais le Récap — et le même geste le coupe. Une corbeille paraît alors
//! devant l'horloge de chaque entrée, pour retirer un doublon ou une ligne fautive ; la suppression
//! est confirmée, puis définitive (`HistoryStore::delete_entry` : ni la relecture du log ni
//! l'import ne la recréent).
//!
//! Les lignes ne voient que `HistoryContext` (immuable) : l'état du mode et la demande de
//! suppression passent par la mémoire temporaire d'egui, comme le menu de correction.

use egui::{Color32, Rect, Sense, Ui};
use overlay_history::EntryKind;

use crate::design::{self, tokens, DsIcon};

/// Durée d'appui sur Alt qui bascule le mode.
pub const HOLD_SECONDS: f64 = 5.0;
/// La place que la corbeille prend devant l'horloge, mode actif.
pub const GUTTER: f32 = 22.0;
/// Combien de temps l'avis de bascule reste affiché.
const NOTICE_SECONDS: f64 = 3.0;

/// Une suppression demandée par une ligne, en attente de confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingDelete {
    pub kind: EntryKind,
    /// Les entrées supprimées ensemble (une ligne d'achats cumule les achats d'un jour).
    pub ids: Vec<i64>,
    /// La question posée (« Supprimer ce combat de l'historique ? »).
    pub question: String,
}

/// L'état du mode, gardé par la fenêtre.
#[derive(Debug, Default)]
pub struct DeleteState {
    pub enabled: bool,
    /// Depuis quand Alt est maintenu (`input.time`).
    alt_since: Option<f64>,
    /// Le mode a déjà basculé pendant cet appui : relâcher Alt avant de recommencer.
    toggled: bool,
}

fn enabled_id() -> egui::Id {
    egui::Id::new("historique-suppression")
}

fn pending_id() -> egui::Id {
    egui::Id::new("historique-suppression-demande")
}

fn notice_id() -> egui::Id {
    egui::Id::new("historique-suppression-avis")
}

/// Le mode est-il actif ? Lu par les lignes.
pub fn enabled(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(enabled_id()))
        .unwrap_or(false)
}

/// La place à laisser devant l'horloge : [`GUTTER`] mode actif, rien sinon.
pub fn gutter(ctx: &egui::Context) -> f32 {
    if enabled(ctx) {
        GUTTER
    } else {
        0.0
    }
}

/// Suit Alt et bascule le mode après [`HOLD_SECONDS`] d'appui. À appeler une fois par frame,
/// avant de peindre les vues.
pub fn track_alt(ctx: &egui::Context, state: &mut DeleteState) {
    let (alt, now) = ctx.input(|input| (input.modifiers.alt, input.time));
    if alt {
        let since = *state.alt_since.get_or_insert(now);
        if state.toggled {
            // Déjà basculé : rien à attendre.
        } else if now - since >= HOLD_SECONDS {
            state.enabled = !state.enabled;
            state.toggled = true;
            tracing::info!(
                ">>> historique : mode suppression {}",
                if state.enabled {
                    "activé"
                } else {
                    "désactivé"
                }
            );
            let text = if state.enabled {
                "Mode suppression activé"
            } else {
                "Mode suppression désactivé"
            };
            ctx.data_mut(|data| {
                data.insert_temp(notice_id(), (text.to_string(), now + NOTICE_SECONDS));
            });
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                (HOLD_SECONDS - (now - since)).max(0.05),
            ));
        }
    } else {
        state.alt_since = None;
        state.toggled = false;
    }
    ctx.data_mut(|data| data.insert_temp(enabled_id(), state.enabled));
}

/// Pour l'essai automatique et les captures : met le mode dans l'état voulu sans appui.
pub fn set_enabled(ctx: &egui::Context, state: &mut DeleteState, enabled: bool) {
    state.enabled = enabled;
    ctx.data_mut(|data| data.insert_temp(enabled_id(), enabled));
}

/// La corbeille d'une entrée, centrée sur `center` — rien hors du mode. Au clic, dépose la
/// demande que [`confirm`] posera.
pub fn trash(ui: &Ui, center: egui::Pos2, id: egui::Id, request: impl FnOnce() -> PendingDelete) {
    if !enabled(ui.ctx()) {
        return;
    }
    let rect = Rect::from_center_size(center, egui::vec2(18.0, 18.0));
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Supprimer de l'historique");
    let tint = if response.hovered() {
        tokens::INFO_ALERT
    } else {
        tokens::OVERLAY_TEXT_MUTED
    };
    super::paint_icon(ui, ui.painter(), center, DsIcon::Delete, 14.0, tint);
    if response.clicked() {
        let pending = request();
        tracing::info!(
            ">>> clic historique.suppression {:?} {:?}",
            pending.kind,
            pending.ids
        );
        ui.ctx()
            .data_mut(|data| data.insert_temp(pending_id(), pending));
    }
}

/// La confirmation d'une suppression demandée, sur toute la fenêtre. Rend la suppression
/// acceptée cette frame.
pub fn confirm(ui: &mut Ui, window: Rect) -> Option<PendingDelete> {
    let pending = ui
        .ctx()
        .data(|data| data.get_temp::<PendingDelete>(pending_id()))?;
    let choice = design::confirm_dialog(pending.question.clone())
        .yes("Supprimer")
        .no("Annuler")
        .over(window)
        .log_name("historique-suppression")
        .show(ui);
    match choice {
        design::ConfirmChoice::Yes => {
            ui.ctx()
                .data_mut(|data| data.remove::<PendingDelete>(pending_id()));
            Some(pending)
        }
        design::ConfirmChoice::No => {
            ui.ctx()
                .data_mut(|data| data.remove::<PendingDelete>(pending_id()));
            None
        }
        design::ConfirmChoice::Pending => None,
    }
}

/// L'avis de bascule, centré au-dessus du bas de `area`, en pastille sombre bordée de bleu.
pub fn paint_notice(ui: &Ui, area: Rect) {
    let Some((text, until)) = ui
        .ctx()
        .data(|data| data.get_temp::<(String, f64)>(notice_id()))
    else {
        return;
    };
    let now = ui.ctx().input(|input| input.time);
    if now >= until {
        ui.ctx()
            .data_mut(|data| data.remove::<(String, f64)>(notice_id()));
        return;
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs_f64(until - now));
    let painter = ui
        .ctx()
        .layer_painter(egui::LayerId::new(egui::Order::Foreground, notice_id()));
    let galley = painter.layout_no_wrap(
        text,
        design::text::label_font(ui.ctx(), 13.0),
        Color32::WHITE,
    );
    let rect = Rect::from_center_size(
        egui::pos2(area.center().x, area.bottom() - 64.0),
        galley.size() + egui::vec2(28.0, 14.0),
    );
    painter.rect_filled(
        rect,
        rect.height() / 2.0,
        Color32::from_rgb(0x26, 0x26, 0x26),
    );
    painter.rect_stroke(
        rect,
        rect.height() / 2.0,
        egui::Stroke::new(1.0, tokens::OVERLAY_ACCENT),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
}
