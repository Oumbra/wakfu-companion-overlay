//! Vue **Achats** — port de `features/purchases/` (site) : recherche (objet ou date), tri récent /
//! ancien, groupes par jour avec le total dépensé ; dans un jour, achats cumulés par objet, la
//! récupération de kamas à l'Hôtel de Vente épinglée en tête.
//!
//! Le modèle ([`groups`]) est séparé du rendu : c'est lui que les tests comparent au site.

use std::collections::HashMap;

use chrono::NaiveDate;
use egui::{Align2, Color32, Rect, Sense, Ui};
use overlay_engine::roster::normalize_wakfu_name;
use overlay_engine::{CatalogIndex, IconKind, IconRef};
use overlay_history::read::PurchaseRow;
use overlay_history::stats::HDV_KAMAS_SALE_ITEM;
use overlay_history::HistoryStore;

pub use super::items::SortOrder;
use super::items::{self, DayTail, ListState};
use super::{corrections, format, suppression, HistoryContext};
use crate::design::{self, text, tokens};
use crate::rarity_bridge::rarity_color;
use crate::remote_icons::RemoteIconTextures;

/// Libellé d'une récupération de kamas (`purchases.hdvSource`).
pub const HDV_LABEL: &str = "Hôtel de vente";

/// L'icône d'une récupération de kamas — `wakassets/itemTypes/614.png`, comme
/// `WAKFU_HDV_KAMAS_ICON_URL` côté site.
pub fn hdv_icon() -> IconRef {
    IconRef {
        kind: IconKind::ItemCategory,
        gfx_id: "614".to_string(),
    }
}

/// Une ligne d'un jour : un objet, cumulé sur la journée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayRow {
    /// Nom affiché (catalogue par id, sinon nom du log ; [`HDV_LABEL`] pour une vente).
    pub name: String,
    pub item_id: Option<i64>,
    pub is_hdv_sale: bool,
    pub quantity: i64,
    pub total_cost: i64,
    last_ms: i64,
    /// Les achats cumulés sur la ligne — ce que la correction d'objet peut viser.
    pub records: Vec<corrections::PurchaseRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayGroup {
    pub day: NaiveDate,
    /// Dépense du jour — ventes à l'HDV exclues.
    pub total_cost: i64,
    pub rows: Vec<DayRow>,
}

fn display_name(row: &PurchaseRow, catalog: &CatalogIndex) -> String {
    if row.item_name.as_deref() == Some(HDV_KAMAS_SALE_ITEM) {
        return HDV_LABEL.to_string();
    }
    row.item_id
        .and_then(|id| catalog.item_name(id))
        .map(str::to_string)
        .or_else(|| row.item_name.clone())
        .unwrap_or_else(|| "Objet inconnu".to_string())
}

/// Les groupes affichés — même filtre, mêmes cumuls, même ordre que `PurchasesComponent.groups`.
pub fn groups(
    rows: &[PurchaseRow],
    query: &str,
    order: SortOrder,
    catalog: &CatalogIndex,
) -> Vec<DayGroup> {
    let query = normalize_wakfu_name(query);
    let mut by_day: Vec<(NaiveDate, Vec<(&PurchaseRow, String)>)> = Vec::new();
    for row in rows {
        let name = display_name(row, catalog);
        let day = format::local_day(row.occurred_at);
        if !query.is_empty()
            && !normalize_wakfu_name(&name).contains(&query)
            && !normalize_wakfu_name(&format::medium_date(day)).contains(&query)
        {
            continue;
        }
        match by_day.iter_mut().find(|(d, _)| *d == day) {
            Some((_, list)) => list.push((row, name)),
            None => by_day.push((day, vec![(row, name)])),
        }
    }
    let mut groups: Vec<DayGroup> = by_day
        .into_iter()
        .map(|(day, records)| {
            let mut rows: Vec<DayRow> = Vec::new();
            let mut index: HashMap<(String, Option<i64>), usize> = HashMap::new();
            let mut total_cost = 0;
            for (record, name) in records {
                let is_hdv_sale = record.item_name.as_deref() == Some(HDV_KAMAS_SALE_ITEM);
                if !is_hdv_sale {
                    total_cost += record.total_cost;
                }
                let key = (name.clone(), record.item_id);
                let reference = corrections::PurchaseRecord {
                    id: record.id,
                    occurred_at: record.occurred_at,
                    quantity: record.quantity,
                    total_cost: record.total_cost,
                };
                match index.get(&key) {
                    Some(&position) => {
                        let row = &mut rows[position];
                        row.quantity += record.quantity;
                        row.total_cost += record.total_cost;
                        row.last_ms = row.last_ms.max(record.occurred_at);
                        row.records.push(reference);
                    }
                    None => {
                        index.insert(key, rows.len());
                        rows.push(DayRow {
                            name,
                            item_id: record.item_id,
                            is_hdv_sale,
                            quantity: record.quantity,
                            total_cost: record.total_cost,
                            last_ms: record.occurred_at,
                            records: vec![reference],
                        });
                    }
                }
            }
            rows.sort_by(|a, b| {
                b.is_hdv_sale
                    .cmp(&a.is_hdv_sale)
                    .then(order.cmp_times(a.last_ms, b.last_ms))
            });
            DayGroup {
                day,
                total_cost,
                rows,
            }
        })
        .collect();
    groups.sort_by(|a, b| {
        let a_time = a.rows.first().map_or(0, |row| row.last_ms);
        let b_time = b.rows.first().map_or(0, |row| row.last_ms);
        order.cmp_times(a_time, b_time)
    });
    groups
}

/// État de la vue : la saisie, le tri, les jours repliés, et les lignes lues dans la base.
pub type AchatsState = ListState<PurchaseRow>;

/// Hauteur d'une ligne : l'icône de 22 px et ses 6 px de marge haute et basse, comme le site.
const ROW_HEIGHT: f32 = 34.0;
/// Côté de l'icône d'objet (`app-item-icon [size]="22"`).
const ICON_SIZE: f32 = 22.0;
/// Retrait de la ligne (`padding-left: 30px` du site), liseré de rareté compris.
const ROW_PAD_LEFT: f32 = 30.0;
/// Écart entre l'icône et le nom (`gap: 10px`).
const ROW_GAP: f32 = 10.0;
const FONT_SIZE: f32 = items::FONT_SIZE;
const HDV_GAIN: Color32 = Color32::from_rgb(0x8B, 0xD3, 0x6B);

/// Rendu dans la zone de contenu d'un panneau.
pub fn show(
    ui: &mut Ui,
    zones: &design::PanelZones,
    state: &mut AchatsState,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) {
    let (catalog, today) = (ctx.catalog, ctx.today);
    state.load(ctx.store, HistoryStore::purchases, "achats");
    // Comme le site, la recherche et le tri portent sur ce qui est chargé.
    let rows = state.rows.as_deref().unwrap_or_default();
    let times: Vec<i64> = rows.iter().map(|row| row.occurred_at).collect();
    let shown = state.pager.visible(&times, true);
    let groups = groups(&rows[..shown], &state.query, state.order, catalog);
    let any_open = groups
        .iter()
        .any(|group| !state.collapsed.contains(&group.day));
    // « Tout replier » / « Tout déplier » (2026-11-30) : un seul niveau ici, les jours.
    if items::list_header(
        ui,
        zones,
        &mut state.query,
        &mut state.order,
        "Rechercher un objet ou une date...",
        "historique.achats",
        (!groups.is_empty()).then_some(any_open),
    ) {
        for group in &groups {
            if any_open {
                state.collapsed.insert(group.day);
            } else {
                state.collapsed.remove(&group.day);
            }
        }
    }
    let pager = &mut state.pager;
    let collapsed_days = &mut state.collapsed;
    let footer = pager.footer(ui, zones, &times, shown, "historique.achats");
    let zones = footer.as_ref().unwrap_or(zones);
    zones.scroll_area(ui, "historique-achats", |ui, width| {
        if groups.is_empty() {
            ui.add(design::label("Aucun achat enregistré.").color(tokens::TEXT_DISABLED));
        }
        for group in &groups {
            let collapsed = collapsed_days.contains(&group.day);
            if items::day_header(
                ui,
                width,
                &format::relative_day(group.day, today),
                DayTail::Kamas(&format::thousands(group.total_cost)),
                !collapsed,
            ) {
                ListState::<PurchaseRow>::toggle(collapsed_days, group.day);
            }
            if collapsed {
                continue;
            }
            for (index, row) in group.rows.iter().enumerate() {
                purchase_row(ui, width, row, index, ctx, textures);
            }
            ui.add_space(6.0);
        }
    });
}

fn purchase_row(
    ui: &mut Ui,
    width: f32,
    row: &DayRow,
    index: usize,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), Sense::hover());
    let painter = ui.painter_at(rect);
    if index % 2 == 1 {
        painter.rect_filled(rect, 0.0, tokens::TABLE_ROW_STRIPE);
    }
    // L'icône : celle de l'objet (catalogue), ou celle de l'Hôtel de vente.
    let icon = if row.is_hdv_sale {
        Some(hdv_icon())
    } else {
        items::paint_rarity_background(
            &painter,
            rect,
            rarity_color(ctx.catalog.find_item_rarity(&row.name, row.item_id)),
            items::PURCHASE_RARITY,
        );
        ctx.catalog.find_item_icon(&row.name, row.item_id)
    };
    let icon_rect = Rect::from_center_size(
        egui::pos2(
            rect.left() + ROW_PAD_LEFT + ICON_SIZE / 2.0,
            rect.center().y,
        ),
        egui::vec2(ICON_SIZE, ICON_SIZE),
    );
    if let Some(icon) = &icon {
        super::paint_remote_icon(ui, &painter, icon_rect, icon, ctx.remote_icons, textures);
    }
    let name_font = text::label_strong_font(ui.ctx(), FONT_SIZE);
    let font = text::label_font(ui.ctx(), FONT_SIZE);
    let cost_right = rect.right() - 15.0;
    let qty_right = cost_right - 130.0;
    // Un objet aux homonymes se corrige (`PurchasesComponent.openInteractMenu`) — jamais une
    // vente à l'HDV, qui n'est pas un objet.
    let fixable = !row.is_hdv_sale && corrections::correctable(ctx, &row.name);
    let fix = egui::pos2(qty_right - 60.0, rect.center().y);
    let name_rect = Rect::from_min_max(
        egui::pos2(icon_rect.right() + ROW_GAP, rect.top()),
        egui::pos2(
            if fixable {
                fix.x - corrections::FIX_SLOT / 2.0 - ROW_GAP
            } else {
                qty_right - 70.0
            },
            rect.max.y,
        ),
    );
    let trigger = fixable
        .then(|| {
            corrections::row_trigger(
                ui,
                rect,
                fix,
                ui.id().with(("achat-correction", row.last_ms, index)),
            )
        })
        .flatten();
    if let Some(pos) = trigger {
        corrections::open(
            ui.ctx(),
            corrections::Request {
                name: row.name.clone(),
                current_id: row.item_id,
                pos,
                target: corrections::Target::Purchases(row.records.clone()),
            },
        );
    }
    // Mode suppression : la corbeille dans la marge, devant l'icône — tous les achats cumulés
    // sur la ligne. Posée après la zone de correction, qui couvre la ligne et prendrait le clic.
    suppression::trash(
        ui,
        egui::pos2(rect.left() + ROW_PAD_LEFT / 2.0, rect.center().y),
        ui.id().with(("achat-suppression", row.last_ms, index)),
        || suppression::PendingDelete {
            kind: overlay_history::EntryKind::Purchase,
            ids: row.records.iter().map(|record| record.id).collect(),
            question: match (row.is_hdv_sale, row.records.len()) {
                (true, 1) => "Supprimer cette récupération de kamas de l'historique ?".to_string(),
                (true, n) => format!("Supprimer ces {n} récupérations de kamas de l'historique ?"),
                (false, 1) => "Supprimer cet achat de l'historique ?".to_string(),
                (false, n) => format!("Supprimer ces {n} achats de l'historique ?"),
            },
        },
    );
    let cost = if row.is_hdv_sale {
        format!("+{}", format::thousands(row.total_cost))
    } else {
        format::thousands(row.total_cost)
    };
    painter.with_clip_rect(name_rect).text(
        name_rect.left_center(),
        Align2::LEFT_CENTER,
        &row.name,
        name_font,
        Color32::WHITE,
    );
    if !row.is_hdv_sale {
        painter.text(
            egui::pos2(qty_right, rect.center().y),
            Align2::RIGHT_CENTER,
            format!("×{}", format::thousands(row.quantity)),
            font.clone(),
            tokens::OVERLAY_TEXT_MUTED,
        );
    }
    super::paint_amount(
        ui,
        &painter,
        egui::pos2(cost_right, rect.center().y),
        &cost,
        font,
        if row.is_hdv_sale {
            HDV_GAIN
        } else {
            tokens::TEXT_GOLD
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i64, name: Option<&str>, item_id: Option<i64>, cost: i64, at: i64) -> PurchaseRow {
        PurchaseRow {
            id,
            item_id,
            item_name: name.map(str::to_string),
            quantity: 1,
            total_cost: cost,
            occurred_at: at,
            game_server: None,
        }
    }

    #[test]
    fn un_jour_cumule_par_objet_et_epingle_la_vente_hdv() {
        let noon = 1_795_780_800_000; // 2026-11-27 12:00 UTC
        let rows = vec![
            row(1, Some("Laine"), None, 100, noon + 3_000),
            row(2, Some(HDV_KAMAS_SALE_ITEM), None, 5_000, noon + 2_000),
            row(3, Some("Laine"), None, 50, noon + 1_000),
            row(4, Some("Plume"), None, 10, noon),
        ];
        let groups = groups(&rows, "", SortOrder::Newest, &CatalogIndex::default());
        assert_eq!(groups.len(), 1);
        let day = &groups[0];
        assert_eq!(day.total_cost, 160, "la vente HDV n'est pas une dépense");
        let names: Vec<&str> = day.rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, vec![HDV_LABEL, "Laine", "Plume"]);
        assert_eq!((day.rows[1].quantity, day.rows[1].total_cost), (2, 150));
        // Recherche sans accents ni casse.
        let found = super::groups(&rows, "HOTEL", SortOrder::Newest, &CatalogIndex::default());
        assert_eq!(found[0].rows.len(), 1);
    }
}
