//! **Corriger un objet** — le menu « Interagir » du site (`ItemPickerComponent` pour le butin d'un
//! combat, `PurchaseReassignPickerComponent` pour les achats).
//!
//! Quand le référentiel porte plusieurs objets du même nom (raretés différentes, « Larme
//! d'Ogrest »…), la résolution par nom seul ne sait pas lequel le log désignait. Une ligne de
//! butin, d'échange ou d'achat concernée porte une petite clé plate ; un clic sur elle, ou un clic
//! droit sur la ligne, ouvre le menu : choisir l'objet juste parmi les homonymes, pour tout ou
//! partie du lot (butin, échange) ou pour les achats cochés (achats). L'écriture passe par
//! `HistoryStore::reassign_fight_loot` / `reassign_trade_item` / `reassign_purchases`, et les vues
//! relisent la base.
//!
//! Depuis le Récap, la correction vise **tous les combats de la période** (ou de la ligne dépliée)
//! qui portent l'objet : la liste, groupée par jour, se coche en entier, par jour ou combat par
//! combat, et le lot entier de chaque combat coché passe sur l'objet choisi.
//!
//! Les vues **demandent** l'ouverture ([`open`]) ; la fenêtre peint le menu par-dessus tout
//! ([`show`]), une fois par frame, et dit si la base a changé.

use std::collections::HashSet;

use egui::{Align2, Color32, Rect, Sense, Ui};
use overlay_engine::{IconRef, WakfuRarity};
use overlay_history::ItemFight;

use super::{format, HistoryContext};
use crate::design::{self, text, tokens, DsIcon};
use crate::remote_icons::RemoteIconTextures;

/// Un achat que la correction peut viser (`PurchaseRecord` du site).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurchaseRecord {
    pub id: i64,
    /// ms UTC.
    pub occurred_at: i64,
    pub quantity: i64,
    pub total_cost: i64,
}

/// Ce que vise la correction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Une ligne du butin d'un combat : son objet tel qu'écrit en base, et sa quantité (borne du
    /// compteur « Modifier »).
    FightLoot {
        fight_id: i64,
        item_name: Option<String>,
        quantity: i64,
    },
    /// Les achats d'une ligne de la vue Achats (cumul d'un objet sur un jour).
    Purchases(Vec<PurchaseRecord>),
    /// Un objet d'un échange, dans son sens — même menu que le butin.
    TradeItem {
        trade_id: i64,
        side: overlay_history::TradeSide,
        item_name: Option<String>,
        quantity: i64,
    },
    /// Une ligne du butin du Récap : les combats de la période qui portent l'objet, du plus
    /// récent au plus ancien.
    RecapLoot {
        item_name: Option<String>,
        /// Libellé de la période (« août 2026 »).
        period: String,
        fights: Vec<ItemFight>,
    },
}

/// Une demande d'ouverture du menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Nom affiché : c'est lui qui désigne les homonymes.
    pub name: String,
    /// L'objet retenu aujourd'hui pour la ligne — surligné, jamais cliquable.
    pub current_id: Option<i64>,
    /// Coin haut gauche voulu (le pointeur du clic droit).
    pub pos: egui::Pos2,
    pub target: Target,
}

/// Le menu ouvert, et ce que l'utilisateur y a réglé.
struct Open {
    request: Request,
    /// Quantité à corriger (butin), de 1 au lot entier.
    quantity: i64,
    /// Achats cochés (achats) ou combats cochés (Récap) — tous au départ, comme le site.
    selected: HashSet<i64>,
}

#[derive(Default)]
pub struct CorrectionState {
    open: Option<Open>,
}

fn request_id() -> egui::Id {
    egui::Id::new("historique-correction-demande")
}

fn modal_id() -> egui::Id {
    egui::Id::new("historique-correction")
}

/// Demande l'ouverture du menu — la fenêtre l'ouvre à la frame suivante.
pub fn open(ctx: &egui::Context, request: Request) {
    tracing::info!(">>> clic historique.correction {}", request.name);
    ctx.data_mut(|data| data.insert_temp(request_id(), request));
}

/// Vrai si l'objet `name` peut être corrigé (il a des homonymes).
pub fn correctable(ctx: &HistoryContext<'_>, name: &str) -> bool {
    !ctx.catalog.item_homonyms(name).is_empty()
}

/// Côté de la clé plate et de sa case (`.loot-fix-btn` : 18 px, glyphe de 13).
pub const FIX_SLOT: f32 = 20.0;
const FIX_GLYPH: f32 = 13.0;

/// La clé plate d'une ligne corrigeable, centrée sur `center`. Rend `true` au clic.
pub fn fix_button(ui: &Ui, center: egui::Pos2, id: egui::Id) -> bool {
    let rect = Rect::from_center_size(center, egui::vec2(FIX_SLOT, FIX_SLOT));
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Clique pour corriger");
    let tint = if response.hovered() {
        tokens::OVERLAY_ACCENT
    } else {
        tokens::OVERLAY_TEXT_MUTED
    };
    super::paint_icon(ui, ui.painter(), center, DsIcon::Wrench, FIX_GLYPH, tint);
    response.clicked()
}

/// La clé plate et le clic droit d'une ligne : rend la position où ouvrir le menu, le cas
/// échéant. `row` est la ligne entière, `fix` le centre de la clé.
pub fn row_trigger(ui: &Ui, row: Rect, fix: egui::Pos2, id: egui::Id) -> Option<egui::Pos2> {
    let response = ui.interact(row, id.with("ligne"), Sense::click());
    if fix_button(ui, fix, id.with("cle")) {
        return Some(fix + egui::vec2(-FIX_SLOT / 2.0, FIX_SLOT / 2.0));
    }
    if response.secondary_clicked() {
        return response.interact_pointer_pos();
    }
    None
}

/// Le menu, s'il est ouvert ; rend `true` si la base vient de changer.
pub fn show(
    ui: &Ui,
    state: &mut CorrectionState,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) -> bool {
    if let Some(request) = ui.ctx().data_mut(|data| {
        let request = data.get_temp::<Request>(request_id());
        data.remove::<Request>(request_id());
        request
    }) {
        let quantity = match &request.target {
            Target::FightLoot { quantity, .. } | Target::TradeItem { quantity, .. } => {
                (*quantity).max(1)
            }
            Target::Purchases(_) | Target::RecapLoot { .. } => 1,
        };
        let selected = match &request.target {
            Target::Purchases(records) => records.iter().map(|record| record.id).collect(),
            Target::RecapLoot { fights, .. } => fights.iter().map(|fight| fight.fight_id).collect(),
            Target::FightLoot { .. } | Target::TradeItem { .. } => HashSet::new(),
        };
        state.open = Some(Open {
            request,
            quantity,
            selected,
        });
    }
    let Some(open) = state.open.as_mut() else {
        return false;
    };
    let candidates = ctx.catalog.item_homonyms(&open.request.name).to_vec();
    let recap = matches!(open.request.target, Target::RecapLoot { .. });
    let width = if recap { RECAP_WIDTH } else { WIDTH };

    let mut chosen = None;
    let response = menu(modal_id(), open.request.pos, width).show(ui.ctx(), |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 4.0);
        title(ui, width);
        ui.add_space(4.0);
        if candidates.len() < 2 {
            return;
        }
        match &open.request.target {
            Target::FightLoot { quantity, .. } | Target::TradeItem { quantity, .. } => {
                quantity_row(ui, &mut open.quantity, (*quantity).max(1));
            }
            Target::Purchases(records) => {
                records_list(ui, records, &mut open.selected);
            }
            Target::RecapLoot { period, fights, .. } => {
                recap::fights(
                    ui,
                    width,
                    (&open.request.name, period),
                    fights,
                    &mut open.selected,
                    ctx,
                    textures,
                );
                ui.add_space(6.0);
                recap::caption(ui, width, "Remplacer par", None);
            }
        }
        let has_selection = match &open.request.target {
            Target::FightLoot { .. } | Target::TradeItem { .. } => true,
            Target::Purchases(_) | Target::RecapLoot { .. } => !open.selected.is_empty(),
        };
        for &id in &candidates {
            if candidate(
                ui,
                width,
                id,
                open.request.current_id,
                (has_selection, recap),
                ctx,
                textures,
            ) {
                chosen = Some(id);
            }
        }
        if let Target::RecapLoot { fights, .. } = &open.request.target {
            recap::footer(ui, width, fights, &open.selected);
        }
    });
    let close = response.should_close() || response.backdrop_response.secondary_clicked();
    let mut changed = false;
    if let (Some(new_id), Some(store)) = (chosen, ctx.store) {
        let result = match &open.request.target {
            Target::FightLoot {
                fight_id,
                item_name,
                ..
            } => store
                .reassign_fight_loot(
                    *fight_id,
                    open.request.current_id,
                    item_name.as_deref(),
                    open.quantity,
                    new_id,
                )
                .map(|moved| moved > 0),
            Target::TradeItem {
                trade_id,
                side,
                item_name,
                ..
            } => store
                .reassign_trade_item(
                    *trade_id,
                    *side,
                    open.request.current_id,
                    item_name.as_deref(),
                    open.quantity,
                    new_id,
                )
                .map(|moved| moved > 0),
            Target::Purchases(records) => {
                let ids: Vec<i64> = records
                    .iter()
                    .map(|record| record.id)
                    .filter(|id| open.selected.contains(id))
                    .collect();
                store
                    .reassign_purchases(&ids, new_id)
                    .map(|changed| changed > 0)
            }
            Target::RecapLoot {
                item_name, fights, ..
            } => fights
                .iter()
                .filter(|fight| open.selected.contains(&fight.fight_id))
                .try_fold(0, |moved, fight| {
                    store
                        .reassign_fight_loot(
                            fight.fight_id,
                            open.request.current_id,
                            item_name.as_deref(),
                            fight.quantity,
                            new_id,
                        )
                        .map(|done| moved + done)
                })
                .map(|moved| moved > 0),
        };
        match result {
            Ok(done) => {
                tracing::info!(
                    "[historique] {} corrigé : objet {:?} -> {new_id}",
                    open.request.name,
                    open.request.current_id
                );
                changed = done;
            }
            Err(err) => tracing::warn!(%err, "historique : correction impossible"),
        }
    }
    if close || chosen.is_some() {
        state.open = None;
    }
    changed
}

/// Largeur du menu (`.item-picker` : 280 px, à l'échelle de la fenêtre).
const WIDTH: f32 = 300.0;
/// Largeur du menu ouvert depuis le Récap : la liste des combats porte heure, donjon et quantité.
const RECAP_WIDTH: f32 = 400.0;
const MARGIN: f32 = 8.0;
/// `--surface-raised`, `--surface-active`, `--border-strong`, `--text-bright`.
pub(super) const FILL: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);
pub(super) const ACTIVE: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
pub(super) const BORDER: Color32 = Color32::from_rgb(0x4D, 0x4D, 0x4D);
pub(super) const BRIGHT: Color32 = Color32::from_rgb(0xF2, 0xF2, 0xF2);
const KAMA_GOLD: Color32 = Color32::from_rgb(255, 215, 0);

/// Le cadre commun des menus de la fenêtre (`.item-picker`, `.class-picker`,
/// `.damage-reassign-picker` du site) : modale sur fond assombri, ancrée en `wanted` (le pointeur)
/// sans déborder de la fenêtre (`updateDisplayPosition`), bord bleu, ombre.
pub(super) fn menu(id: egui::Id, wanted: egui::Pos2, width: f32) -> MenuModal {
    MenuModal { id, wanted, width }
}

pub(super) struct MenuModal {
    id: egui::Id,
    wanted: egui::Pos2,
    width: f32,
}

impl MenuModal {
    pub(super) fn show<R>(
        self,
        ctx: &egui::Context,
        add_contents: impl FnOnce(&mut Ui) -> R,
    ) -> egui::ModalResponse<R> {
        let screen = ctx.content_rect();
        let size = ctx
            .memory(|memory| memory.area_rect(self.id))
            .map_or(egui::vec2(self.width, 200.0), |rect| rect.size());
        let pos = egui::pos2(
            self.wanted
                .x
                .min(screen.right() - size.x - MARGIN)
                .max(MARGIN),
            self.wanted
                .y
                .min(screen.bottom() - size.y - MARGIN)
                .max(MARGIN),
        );
        let frame = egui::Frame::new()
            .fill(FILL)
            .stroke(egui::Stroke::new(1.0, tokens::OVERLAY_ACCENT))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(10))
            .shadow(egui::Shadow {
                offset: [0, 8],
                blur: 24,
                spread: 0,
                color: Color32::from_black_alpha(150),
            });
        egui::Modal::new(self.id)
            .area(
                egui::Modal::default_area(self.id)
                    .anchor(Align2::LEFT_TOP, pos.to_vec2() - screen.min.to_vec2()),
            )
            .backdrop_color(Color32::from_black_alpha(102))
            .frame(frame)
            .show(ctx, add_contents)
    }
}

/// Texte en capitales espacées.
pub(super) fn spaced_caps(
    ui: &Ui,
    label: &str,
    size: f32,
    color: Color32,
    strong: bool,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &label.to_uppercase(),
        0.0,
        egui::TextFormat {
            font_id: if strong {
                text::label_strong_font(ui.ctx(), size)
            } else {
                text::label_font(ui.ctx(), size)
            },
            color,
            extra_letter_spacing: 0.5,
            ..Default::default()
        },
    );
    ui.painter().layout_job(job)
}

/// « INTERAGIR », en bleu (`.item-picker-title`).
fn title(ui: &mut Ui, width: f32) {
    let galley = spaced_caps(ui, "Interagir", 12.5, tokens::OVERLAY_ACCENT, true);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, galley.size().y), Sense::hover());
    ui.painter()
        .galley(rect.left_top(), galley, tokens::OVERLAY_ACCENT);
}

/// « Modifier » et le compteur de quantité (`.item-picker-modify-row`).
fn quantity_row(ui: &mut Ui, quantity: &mut i64, max: i64) {
    *quantity = (*quantity).clamp(1, max);
    let stepper = design::stepper(quantity)
        .range(1..=max)
        .size(26.0)
        .field_width(44.0)
        .log_name("historique.correction.quantite");
    let stepper_width = stepper.desired_size().0.unwrap_or(110.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(WIDTH, 32.0), Sense::hover());
    ui.painter().text(
        egui::pos2(rect.left() + 2.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Modifier",
        text::label_font(ui.ctx(), 13.0),
        BRIGHT,
    );
    ui.put(
        Rect::from_min_size(
            egui::pos2(rect.right() - 2.0 - stepper_width, rect.center().y - 13.0),
            egui::vec2(stepper_width, 26.0),
        ),
        stepper,
    );
}

/// Les achats à réattribuer, cochés (`.purchase-reassign-records`).
fn records_list(ui: &mut Ui, records: &[PurchaseRecord], selected: &mut HashSet<i64>) {
    let label = spaced_caps(
        ui,
        "Lignes à réattribuer",
        11.5,
        tokens::OVERLAY_TEXT_MUTED,
        false,
    );
    let (rect, _) = ui.allocate_exact_size(egui::vec2(WIDTH, label.size().y + 2.0), Sense::hover());
    ui.painter().galley(
        rect.left_top() + egui::vec2(2.0, 2.0),
        label,
        tokens::OVERLAY_TEXT_MUTED,
    );
    egui::ScrollArea::vertical()
        .id_salt("historique-correction-achats")
        .max_height(154.0)
        .show(ui, |ui| {
            for record in records {
                let (row, response) =
                    ui.allocate_exact_size(egui::vec2(WIDTH, 26.0), Sense::click());
                let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                if response.clicked() && !selected.remove(&record.id) {
                    selected.insert(record.id);
                }
                let checked = selected.contains(&record.id);
                let painter = ui.painter_at(row);
                let border = if response.hovered() {
                    tokens::OVERLAY_ACCENT
                } else {
                    BORDER
                };
                painter.rect_filled(row, 5.0, FILL);
                painter.rect_stroke(
                    row,
                    5.0,
                    egui::Stroke::new(1.0, border),
                    egui::StrokeKind::Inside,
                );
                let boxed = Rect::from_center_size(
                    egui::pos2(row.left() + 14.0, row.center().y),
                    egui::vec2(13.0, 13.0),
                );
                if checked {
                    painter.rect_filled(boxed, 3.0, tokens::OVERLAY_ACCENT);
                    super::paint_icon(
                        ui,
                        &painter,
                        boxed.center(),
                        DsIcon::Victory,
                        9.0,
                        Color32::BLACK,
                    );
                } else {
                    painter.rect_stroke(
                        boxed,
                        3.0,
                        egui::Stroke::new(1.0, tokens::OVERLAY_TEXT_MUTED),
                        egui::StrokeKind::Inside,
                    );
                }
                let font = text::label_font(ui.ctx(), 12.5);
                let time = painter.text(
                    egui::pos2(boxed.right() + 7.0, row.center().y),
                    Align2::LEFT_CENTER,
                    format::time_of_day(record.occurred_at),
                    font.clone(),
                    tokens::OVERLAY_TEXT_MUTED,
                );
                painter.text(
                    egui::pos2(time.right() + 62.0, row.center().y),
                    Align2::RIGHT_CENTER,
                    format!("×{}", format::thousands(record.quantity)),
                    font.clone(),
                    BRIGHT,
                );
                super::paint_amount(
                    ui,
                    &painter,
                    egui::pos2(row.right() - 8.0, row.center().y),
                    &format::thousands(record.total_cost),
                    font,
                    KAMA_GOLD,
                );
            }
        });
}

/// Un objet candidat (`.item-picker-item`) : gemme de rareté, icône, nom ; depuis le Récap
/// (`with_rarity`), la rareté en toutes lettres à droite. Rend `true` au clic.
fn candidate(
    ui: &mut Ui,
    width: f32,
    id: i64,
    current: Option<i64>,
    (has_selection, with_rarity): (bool, bool),
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) -> bool {
    let is_current = current == Some(id);
    let enabled = !is_current && has_selection;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (row, response) = ui.allocate_exact_size(egui::vec2(width, 34.0), sense);
    let response = if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else if !is_current {
        response.on_hover_text(if with_rarity {
            "Cochez au moins un combat"
        } else {
            "Sélectionnez au moins une ligne"
        })
    } else {
        response
    };
    let name = ctx
        .catalog
        .item_name(id)
        .unwrap_or("Objet inconnu")
        .to_string();
    let rarity = ctx.catalog.find_item_rarity(&name, Some(id));
    let painter = ui.painter_at(row);
    let (fill, border) = if is_current || (enabled && response.hovered()) {
        (ACTIVE, tokens::OVERLAY_ACCENT)
    } else {
        (FILL, BORDER)
    };
    painter.rect_filled(row, 5.0, fill);
    painter.rect_stroke(
        row,
        5.0,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    let gem = Rect::from_center_size(
        egui::pos2(row.left() + 8.0 + 6.0, row.center().y),
        egui::vec2(12.0, 12.0),
    );
    super::paint_remote_icon(
        ui,
        &painter,
        gem,
        &IconRef::for_rarity(rarity),
        ctx.remote_icons,
        textures,
    );
    let icon = Rect::from_center_size(
        egui::pos2(gem.right() + 8.0 + 11.0, row.center().y),
        egui::vec2(22.0, 22.0),
    );
    if let Some(item_icon) = ctx.catalog.find_item_icon(&name, Some(id)) {
        super::paint_remote_icon(ui, &painter, icon, &item_icon, ctx.remote_icons, textures);
    }
    let mut name_right = row.right() - 8.0;
    if with_rarity {
        let (label, color) = if is_current {
            (
                format!("{} · actuelle", rarity_label(rarity)),
                tokens::OVERLAY_TEXT_MUTED,
            )
        } else {
            (
                rarity_label(rarity).to_string(),
                crate::rarity_bridge::rarity_color(rarity),
            )
        };
        let drawn = painter.text(
            egui::pos2(row.right() - 10.0, row.center().y),
            Align2::RIGHT_CENTER,
            label,
            text::label_font(ui.ctx(), 12.0),
            color,
        );
        name_right = drawn.left() - 8.0;
    }
    let name_rect = Rect::from_min_max(
        egui::pos2(icon.right() + 8.0, row.top()),
        egui::pos2(name_right, row.bottom()),
    );
    painter.with_clip_rect(name_rect).text(
        name_rect.left_center(),
        Align2::LEFT_CENTER,
        &name,
        text::label_font(ui.ctx(), 13.5),
        BRIGHT,
    );
    // Désactivé : tout à 55 % (`opacity: 0.55`).
    if !enabled {
        painter.rect_filled(row, 5.0, Color32::from_black_alpha(100));
    }
    response.clicked() && enabled
}

/// Le nom d'une rareté, au féminin (« une rareté commune »).
fn rarity_label(rarity: WakfuRarity) -> &'static str {
    match rarity {
        WakfuRarity::Old => "Ancienne",
        WakfuRarity::Common => "Commune",
        WakfuRarity::Rare => "Rare",
        WakfuRarity::Mythical => "Mythique",
        WakfuRarity::Legendary => "Légendaire",
        WakfuRarity::Memory => "Souvenir",
        WakfuRarity::Epic => "Épique",
        WakfuRarity::Relic => "Relique",
    }
}

/// Le menu ouvert depuis le Récap : les combats concernés, à cocher.
mod recap {
    use std::collections::HashSet;

    use chrono::NaiveDate;
    use egui::{Align2, Color32, Rect, Sense, Ui};
    use overlay_history::ItemFight;

    use super::super::{format, HistoryContext};
    use super::{spaced_caps, BRIGHT};
    use crate::design::{text, tokens, DsIcon};
    use crate::remote_icons::RemoteIconTextures;

    const FIGHT_ROW: f32 = 30.0;
    const DAY_ROW: f32 = 26.0;
    /// Combats visibles sans défiler, sous leur titre de jour.
    const VISIBLE_ROWS: f32 = 5.0;
    const LIST_FILL: Color32 = Color32::from_rgb(0x13, 0x16, 0x1A);
    const LIST_BORDER: Color32 = Color32::from_rgb(0x2F, 0x35, 0x3C);
    const ALL_FILL: Color32 = Color32::from_rgb(0x1E, 0x22, 0x28);
    const DAY_FILL: Color32 = Color32::from_rgb(0x20, 0x25, 0x2B);
    const DAY_GOLD: Color32 = Color32::from_rgb(0xF4, 0xD8, 0x9E);
    const ROW_LINE: Color32 = Color32::from_rgb(0x1E, 0x22, 0x27);
    const ROW_HOVER: Color32 = Color32::from_rgb(0x1B, 0x20, 0x26);
    const OFF: Color32 = Color32::from_rgb(0x5E, 0x63, 0x6A);
    const SOFT: Color32 = Color32::from_rgb(0xC9, 0xCD, 0xD2);
    const BOX_FILL: Color32 = Color32::from_rgb(0x0F, 0x12, 0x15);
    const BOX_BORDER: Color32 = Color32::from_rgb(0x5D, 0x66, 0x70);

    /// L'état d'une case : un combat est coché ou non ; un jour ou « Tout cocher » peut l'être en
    /// partie.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Check {
        Off,
        On,
        Mixed,
    }

    fn check_of<'f>(
        fights: impl IntoIterator<Item = &'f ItemFight>,
        selected: &HashSet<i64>,
    ) -> Check {
        let (mut on, mut total) = (0, 0);
        for fight in fights {
            total += 1;
            on += usize::from(selected.contains(&fight.fight_id));
        }
        match on {
            0 => Check::Off,
            n if n == total => Check::On,
            _ => Check::Mixed,
        }
    }

    /// Coche tout si la case n'est pas pleine, sinon décoche tout.
    fn flip<'f>(
        fights: impl IntoIterator<Item = &'f ItemFight> + Clone,
        selected: &mut HashSet<i64>,
    ) {
        let fill = check_of(fights.clone(), selected) != Check::On;
        for fight in fights {
            if fill {
                selected.insert(fight.fight_id);
            } else {
                selected.remove(&fight.fight_id);
            }
        }
    }

    fn paint_check(ui: &Ui, painter: &egui::Painter, center: egui::Pos2, check: Check) {
        let rect = Rect::from_center_size(center, egui::vec2(15.0, 15.0));
        match check {
            Check::On => {
                painter.rect_filled(rect, 3.0, tokens::OVERLAY_ACCENT);
                super::super::paint_icon(
                    ui,
                    painter,
                    center,
                    DsIcon::Victory,
                    10.0,
                    Color32::BLACK,
                );
            }
            Check::Mixed => {
                painter.rect_filled(rect, 3.0, BOX_FILL);
                painter.rect_stroke(
                    rect,
                    3.0,
                    egui::Stroke::new(1.5, tokens::OVERLAY_ACCENT),
                    egui::StrokeKind::Inside,
                );
                painter.rect_filled(
                    Rect::from_center_size(center, egui::vec2(8.0, 2.0)),
                    1.0,
                    tokens::OVERLAY_ACCENT,
                );
            }
            Check::Off => {
                painter.rect_filled(rect, 3.0, BOX_FILL);
                painter.rect_stroke(
                    rect,
                    3.0,
                    egui::Stroke::new(1.5, BOX_BORDER),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }

    /// Un intitulé en capitales grises, et un compte à droite.
    pub(super) fn caption(ui: &mut Ui, width: f32, label: &str, count: Option<String>) {
        let galley = spaced_caps(ui, label, 11.0, tokens::OVERLAY_TEXT_MUTED, false);
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(width, galley.size().y + 4.0), Sense::hover());
        ui.painter().galley(
            rect.left_top() + egui::vec2(2.0, 2.0),
            galley,
            tokens::OVERLAY_TEXT_MUTED,
        );
        if let Some(count) = count {
            ui.painter().text(
                egui::pos2(rect.right() - 2.0, rect.center().y),
                Align2::RIGHT_CENTER,
                count,
                text::label_font(ui.ctx(), 12.0),
                SOFT,
            );
        }
    }

    /// Le nom et la période (« Larme d'Ogrest · août 2026 »), les combats groupés par jour avec
    /// leurs cases, et « Tout cocher ».
    pub(super) fn fights(
        ui: &mut Ui,
        width: f32,
        (name, period): (&str, &str),
        fights: &[ItemFight],
        selected: &mut HashSet<i64>,
        ctx: &HistoryContext<'_>,
        textures: &mut RemoteIconTextures,
    ) {
        let mut job = egui::text::LayoutJob::default();
        job.append(
            name,
            0.0,
            egui::TextFormat {
                font_id: text::label_strong_font(ui.ctx(), 13.0),
                color: BRIGHT,
                ..Default::default()
            },
        );
        job.append(
            &format!(" · {period}"),
            0.0,
            egui::TextFormat {
                font_id: text::label_font(ui.ctx(), 13.0),
                color: SOFT,
                ..Default::default()
            },
        );
        job.wrap.max_width = width;
        job.wrap.max_rows = 1;
        let galley = ui.painter().layout_job(job);
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(width, galley.size().y + 4.0), Sense::hover());
        ui.painter().galley(rect.left_top(), galley, BRIGHT);

        let checked = fights
            .iter()
            .filter(|fight| selected.contains(&fight.fight_id))
            .count();
        caption(
            ui,
            width,
            "Combats concernés",
            Some(format!("{checked} / {}", fights.len())),
        );
        if fights.is_empty() {
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new("Aucun combat de la période ne porte cet objet.")
                    .color(tokens::OVERLAY_TEXT_MUTED),
            );
            return;
        }

        // « Tout cocher ».
        let (row, response) = ui.allocate_exact_size(egui::vec2(width, 30.0), Sense::click());
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            tracing::info!(">>> clic historique.correction.recap.tout");
            flip(fights, selected);
        }
        let painter = ui.painter();
        painter.rect_filled(row, 4.0, ALL_FILL);
        painter.rect_stroke(
            row,
            4.0,
            egui::Stroke::new(
                1.0,
                if response.hovered() {
                    tokens::OVERLAY_ACCENT
                } else {
                    LIST_BORDER
                },
            ),
            egui::StrokeKind::Inside,
        );
        paint_check(
            ui,
            painter,
            egui::pos2(row.left() + 16.0, row.center().y),
            check_of(fights, selected),
        );
        painter.text(
            egui::pos2(row.left() + 32.0, row.center().y),
            Align2::LEFT_CENTER,
            "Tout cocher",
            text::label_strong_font(ui.ctx(), 13.0),
            BRIGHT,
        );

        // Les combats, par jour (ils arrivent du plus récent au plus ancien).
        let mut days: Vec<(NaiveDate, Vec<&ItemFight>)> = Vec::new();
        for fight in fights {
            let day = format::local_day(fight.started_at);
            match days.last_mut() {
                Some((last, list)) if *last == day => list.push(fight),
                _ => days.push((day, vec![fight])),
            }
        }
        let content = days.len() as f32 * DAY_ROW + fights.len() as f32 * FIGHT_ROW;
        let height = content.min(DAY_ROW + VISIBLE_ROWS * FIGHT_ROW);
        let (frame, _) = ui.allocate_exact_size(egui::vec2(width, height + 2.0), Sense::hover());
        ui.painter().rect_filled(frame, 4.0, LIST_FILL);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(frame.shrink(1.0)));
        egui::ScrollArea::vertical()
            .id_salt("historique-correction-recap")
            .max_height(height)
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                let inner = ui.available_width();
                let viewport = ui.clip_rect();
                let mut headers: Vec<Rect> = Vec::with_capacity(days.len());
                for (index, (day, list)) in days.iter().enumerate() {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(inner, DAY_ROW), Sense::hover());
                    headers.push(rect);
                    if day_header(ui, rect, ("jour", index), *day, list, selected, ctx) {
                        flip(list.iter().copied(), selected);
                    }
                    for fight in list {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(inner, FIGHT_ROW), Sense::hover());
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        let on = selected.contains(&fight.fight_id);
                        if fight_row(ui, rect, fight, on, ctx, textures)
                            && !selected.remove(&fight.fight_id)
                        {
                            selected.insert(fight.fight_id);
                        }
                    }
                }
                // Le titre du jour défilé reste collé en haut, poussé par le suivant.
                let current = headers.iter().rposition(|rect| rect.top() < viewport.top());
                if let Some(index) = current {
                    let mut top = viewport.top();
                    if let Some(next) = headers.get(index + 1) {
                        top = top.min(next.top() - DAY_ROW);
                    }
                    let rect = Rect::from_min_size(
                        egui::pos2(headers[index].left(), top),
                        egui::vec2(inner, DAY_ROW),
                    );
                    let (day, list) = &days[index];
                    if day_header(ui, rect, ("jour-colle", index), *day, list, selected, ctx) {
                        flip(list.iter().copied(), selected);
                    }
                }
            });
        ui.painter().rect_stroke(
            frame,
            4.0,
            egui::Stroke::new(1.0, LIST_BORDER),
            egui::StrokeKind::Inside,
        );
    }

    /// Le titre d'un jour : sa case, sa date, son nombre de combats. Rend `true` au clic.
    fn day_header(
        ui: &Ui,
        rect: Rect,
        salt: (&str, usize),
        day: NaiveDate,
        list: &[&ItemFight],
        selected: &HashSet<i64>,
        ctx: &HistoryContext<'_>,
    ) -> bool {
        let response = ui
            .interact(rect, ui.id().with(salt), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let painter = ui.painter_at(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, 0.0, DAY_FILL);
        painter.hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            egui::Stroke::new(1.0, LIST_BORDER),
        );
        paint_check(
            ui,
            &painter,
            egui::pos2(rect.left() + 16.0, rect.center().y),
            check_of(list.iter().copied(), selected),
        );
        painter.text(
            egui::pos2(rect.left() + 32.0, rect.center().y),
            Align2::LEFT_CENTER,
            format::relative_day(day, ctx.today),
            text::label_strong_font(ui.ctx(), 12.5),
            DAY_GOLD,
        );
        painter.text(
            egui::pos2(rect.right() - 12.0, rect.center().y),
            Align2::RIGHT_CENTER,
            format!("{} combat(s)", list.len()),
            text::label_font(ui.ctx(), 12.0),
            tokens::OVERLAY_TEXT_MUTED,
        );
        if response.clicked() {
            tracing::info!(">>> clic historique.correction.recap.jour {day}");
        }
        response.clicked()
    }

    /// Un combat : case, heure, vignette et nom du donjon (ou de la famille), quantité. Rend
    /// `true` au clic.
    fn fight_row(
        ui: &Ui,
        rect: Rect,
        fight: &ItemFight,
        on: bool,
        ctx: &HistoryContext<'_>,
        textures: &mut RemoteIconTextures,
    ) -> bool {
        let response = ui
            .interact(
                rect,
                ui.id().with(("combat", fight.fight_id)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let painter = ui.painter_at(rect.intersect(ui.clip_rect()));
        if response.hovered() {
            painter.rect_filled(rect, 0.0, ROW_HOVER);
        }
        painter.hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            egui::Stroke::new(1.0, ROW_LINE),
        );
        paint_check(
            ui,
            &painter,
            egui::pos2(rect.left() + 16.0, rect.center().y),
            if on { Check::On } else { Check::Off },
        );
        let font = text::label_font(ui.ctx(), 12.5);
        painter.text(
            egui::pos2(rect.left() + 32.0, rect.center().y),
            Align2::LEFT_CENTER,
            format::time_of_day(fight.started_at),
            font.clone(),
            if on { tokens::OVERLAY_TEXT_MUTED } else { OFF },
        );
        let thumb = Rect::from_center_size(
            egui::pos2(rect.left() + 32.0 + 46.0 + 18.0, rect.center().y),
            egui::vec2(36.0, 18.0),
        );
        let (label, picture) = match (fight.dungeon_id, fight.family_id) {
            (Some(id), _) => {
                let entry = ctx.dungeons.find_by_id(id);
                (
                    entry.map_or_else(|| "Donjon inconnu".to_string(), |d| d.fr.clone()),
                    entry.and_then(|d| d.picture.clone()),
                )
            }
            (None, Some(family)) => (
                super::super::family_name(family)
                    .unwrap_or("Sans famille")
                    .to_string(),
                super::super::family_picture(family),
            ),
            (None, None) => ("Hors donjon".to_string(), None),
        };
        match &picture {
            Some(picture) => {
                super::super::paint_remote_icon(
                    ui,
                    &painter,
                    thumb,
                    picture,
                    ctx.remote_icons,
                    textures,
                );
            }
            None => super::super::paint_icon(
                ui,
                &painter,
                thumb.center(),
                if fight.dungeon_id.is_some() {
                    DsIcon::Dungeon
                } else {
                    DsIcon::Paw
                },
                14.0,
                tokens::OVERLAY_TEXT_MUTED,
            ),
        }
        if !on {
            painter.rect_filled(thumb, 0.0, Color32::from_black_alpha(110));
        }
        let quantity = painter.text(
            egui::pos2(rect.right() - 12.0, rect.center().y),
            Align2::RIGHT_CENTER,
            format!("×{}", format::thousands(fight.quantity)),
            text::label_strong_font(ui.ctx(), 12.5),
            if on { BRIGHT } else { OFF },
        );
        let name = Rect::from_min_max(
            egui::pos2(thumb.right() + 8.0, rect.top()),
            egui::pos2(quantity.left() - 8.0, rect.bottom()),
        );
        painter
            .with_clip_rect(name.intersect(painter.clip_rect()))
            .text(
                name.left_center(),
                Align2::LEFT_CENTER,
                label,
                font,
                if on { SOFT } else { OFF },
            );
        if response.clicked() {
            tracing::info!(
                ">>> clic historique.correction.recap.combat {}",
                fight.fight_id
            );
        }
        response.clicked()
    }

    /// Ce qu'un clic sur un objet fera, ou ce qu'il manque pour cliquer.
    pub(super) fn footer(ui: &mut Ui, width: f32, fights: &[ItemFight], selected: &HashSet<i64>) {
        if fights.is_empty() {
            return;
        }
        let (count, quantity) = fights
            .iter()
            .filter(|fight| selected.contains(&fight.fight_id))
            .fold((0, 0), |(count, quantity), fight| {
                (count + 1, quantity + fight.quantity)
            });
        let font = text::label_font(ui.ctx(), 12.0);
        let strong = text::label_strong_font(ui.ctx(), 12.0);
        let mut job = egui::text::LayoutJob::default();
        let mut push = |part: &str, bold: bool| {
            job.append(
                part,
                0.0,
                egui::TextFormat {
                    font_id: if bold { strong.clone() } else { font.clone() },
                    color: if bold {
                        BRIGHT
                    } else {
                        tokens::OVERLAY_TEXT_MUTED
                    },
                    ..Default::default()
                },
            );
        };
        if count == 0 {
            push("Cochez au moins un combat.", false);
        } else {
            push("Un clic sur un objet réattribue ", false);
            push(&format!("×{}", format::thousands(quantity)), true);
            push(" dans ", false);
            push(&format!("{count} combat(s)"), true);
            push(".", false);
        }
        job.wrap.max_width = width;
        let galley = ui.painter().layout_job(job);
        ui.add_space(2.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, galley.size().y), Sense::hover());
        ui.painter().galley(rect.left_top(), galley, BRIGHT);
    }
}
