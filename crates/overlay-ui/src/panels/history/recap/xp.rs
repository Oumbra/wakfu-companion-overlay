//! La section **Expérience** du Récap : l'XP gagnée par personnage sur la période, en mode Cumulé
//! comme dans chaque ligne dépliée des modes Donjon & Famille et Type.
//!
//! Demande de l'utilisateur (2026-11-30) : une ligne de recherche et de tri sous l'en-tête (tri par
//! quantité d'XP par défaut, ou par nom ; un second clic sur le tri actif inverse le sens), et les
//! personnages **regroupés par compte** (onglet « Personnages ») pour mieux s'y retrouver :
//!
//! - un seul compte : la liste telle quelle, sans titre de compte ;
//! - deux comptes et la place pour deux colonnes : les comptes côte à côte ;
//! - sinon : un groupe repliable par compte, dans l'ordre de l'onglet « Personnages ».
//!
//! Les personnages absents du roster forment le groupe « Autres personnages », en dernier.

use std::collections::{HashMap, HashSet};

use egui::{Align2, Color32, Rect, Sense, Ui};
use overlay_engine::roster::normalize_wakfu_name;
use overlay_engine::RosterIndex;
use overlay_history::stats::XpTotal;

use super::super::items::{self, DayTail};
use super::super::{format, HistoryContext};
use super::{empty_line, section_header, Fold, SECTION_ICON};
use crate::design::{text, tokens, DsIcon};

/// Le tri des personnages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum XpSort {
    /// Le plus gros gain d'abord — le défaut.
    #[default]
    Amount,
    /// Ordre alphabétique.
    Name,
}

/// Recherche et tri de l'expérience, partagés par toutes les sections Expérience de la vue.
#[derive(Debug, Default)]
pub struct XpFilter {
    pub query: String,
    pub sort: XpSort,
    /// Sens inversé (second clic sur le tri actif).
    pub reverse: bool,
}

/// Hauteur d'une ligne de personnage : nom et gain, puis la barre.
const ROW_HEIGHT: f32 = 32.0;

/// Teinte du gain d'un personnage : bleu-gris, distinct du cyan de la barre de progression.
const XP_GAIN: Color32 = Color32::from_rgb(0x9F, 0xB4, 0xC7);
/// En dessous, deux comptes ne tiennent plus côte à côte : ils passent en groupes repliables.
const SIDE_BY_SIDE_MIN: f32 = 620.0;
const COLUMN_GAP: f32 = 16.0;
const SWITCH_WIDTH: f32 = 64.0;
const SWITCH_TEXT: f32 = 11.0;
/// Suffixe de clé du groupe des personnages hors roster.
const OTHERS: &str = "autres";

/// Les personnages d'un compte.
struct AccountGroup<'a> {
    /// Suffixe de la clé de repli : le rang du compte, ou [`OTHERS`].
    key: String,
    label: String,
    rows: Vec<&'a XpTotal>,
}

/// Les clés de repli des groupes de comptes d'une section — celles que « Tout replier » referme.
pub(super) fn account_keys(section_key: &str, roster: Option<&RosterIndex>) -> Vec<String> {
    let count = roster.map_or(0, RosterIndex::account_count);
    (0..count)
        .map(|index| index.to_string())
        .chain(std::iter::once(OTHERS.to_string()))
        .map(|suffix| group_key(section_key, &suffix))
        .collect()
}

fn group_key(section_key: &str, suffix: &str) -> String {
    format!("{section_key}/compte/{suffix}")
}

/// La section : en-tête repliable, recherche et tri dès deux personnages, puis la liste.
#[allow(clippy::too_many_arguments)]
pub(super) fn section(
    ui: &mut Ui,
    width: f32,
    xp: &[XpTotal],
    filter: &mut XpFilter,
    classes: &HashMap<String, (String, overlay_engine::Gender)>,
    ctx: &HistoryContext<'_>,
    fold: Fold<'_>,
    log_name: &str,
) {
    // Un personnage présent sans XP gagnée n'apprend rien.
    let rows: Vec<&XpTotal> = xp.iter().filter(|xp| xp.amount > 0).collect();
    let count = if rows.is_empty() {
        String::new()
    } else {
        format!("{} personnage(s)", rows.len())
    };
    let Fold { collapsed, key } = fold;
    if !section_header(
        ui,
        width,
        DsIcon::HeaderXp,
        Color32::WHITE,
        "Expérience",
        &count,
        Fold::new(collapsed, key.clone()),
    ) {
        return;
    }
    if rows.is_empty() {
        empty_line(ui, width, "Aucune XP enregistrée pour le moment.");
        return;
    }
    if rows.len() > 1 {
        controls(ui, width, filter, log_name);
        ui.add_space(6.0);
    }
    // La barre se mesure au meilleur gain de toute la section : elle ne bouge pas pendant une
    // recherche, et deux comptes côte à côte restent comparables.
    let best = rows.iter().map(|xp| xp.amount).max().unwrap_or(1).max(1);
    let shown = sorted(&rows, filter);
    if shown.is_empty() {
        empty_line(
            ui,
            width,
            "Aucun personnage ne correspond à cette recherche.",
        );
        return;
    }
    let groups = by_account(&shown, ctx.roster);
    let paint = |ui: &mut Ui, width: f32, rows: &[&XpTotal]| {
        for entry in rows {
            paint_row(ui, width, entry, best, classes, ctx);
        }
    };
    match groups.as_slice() {
        [single] => paint(ui, width, &single.rows),
        [first, second] if width >= SIDE_BY_SIDE_MIN => {
            side_by_side(ui, width, [first, second], &paint);
        }
        _ => {
            for group in &groups {
                if account_header(ui, width, &key, group, collapsed) {
                    paint(ui, width, &group.rows);
                }
            }
        }
    }
}

/// Recherche et tri : le champ prend la largeur laissée par le switch `Az` / `Nb`.
fn controls(ui: &mut Ui, width: f32, filter: &mut XpFilter, log_name: &str) {
    let tooltip = |mode: XpSort, label: &str| {
        if filter.sort == mode {
            format!("{label} {}", if filter.reverse { "▲" } else { "▼" })
        } else {
            label.to_string()
        }
    };
    let (name_tip, amount_tip) = (
        tooltip(XpSort::Name, "Nom"),
        tooltip(XpSort::Amount, "Quantité d'XP"),
    );
    let before = filter.sort;
    let switch = super::super::switch(&mut filter.sort)
        .text_size(SWITCH_TEXT)
        .width(SWITCH_WIDTH)
        .slot(XpSort::Name, name_tip)
        .glyph("Az")
        .slot(XpSort::Amount, amount_tip)
        .glyph("Nb")
        .reclickable(true)
        .log_name(format!("{log_name}.tri"));
    let switch_width = switch.desired_size().x;
    let mut changed = false;
    ui.horizontal(|ui| {
        let gap = ui.spacing().item_spacing.x;
        ui.add(
            super::super::search_field(&mut filter.query, "Rechercher un personnage...")
                .clearable(true)
                .width(width - switch_width - gap)
                .log_name(format!("{log_name}.recherche")),
        );
        changed = ui.add(switch).changed();
    });
    if changed {
        filter.reverse = filter.sort == before && !filter.reverse;
    }
}

/// Les personnages qui passent la recherche, dans l'ordre choisi.
fn sorted<'a>(rows: &[&'a XpTotal], filter: &XpFilter) -> Vec<&'a XpTotal> {
    let query = normalize_wakfu_name(filter.query.trim());
    let mut shown: Vec<(String, &XpTotal)> = rows
        .iter()
        .map(|entry| (normalize_wakfu_name(&entry.name), *entry))
        .filter(|(name, _)| query.is_empty() || name.contains(&query))
        .collect();
    match filter.sort {
        XpSort::Amount => {
            shown.sort_by(|(a_name, a), (b_name, b)| {
                b.amount.cmp(&a.amount).then_with(|| a_name.cmp(b_name))
            });
        }
        XpSort::Name => shown.sort_by(|(a, _), (b, _)| a.cmp(b)),
    }
    if filter.reverse {
        shown.reverse();
    }
    shown.into_iter().map(|(_, entry)| entry).collect()
}

/// Les personnages rangés par compte, dans l'ordre de l'onglet « Personnages », les inconnus en
/// dernier ; l'ordre de tri est gardé dans chaque compte.
fn by_account<'a>(rows: &[&'a XpTotal], roster: Option<&RosterIndex>) -> Vec<AccountGroup<'a>> {
    let mut by_index: Vec<(Option<usize>, Vec<&'a XpTotal>)> = Vec::new();
    for entry in rows {
        let account = roster.and_then(|roster| roster.account_of(&entry.name));
        match by_index.iter_mut().find(|(index, _)| *index == account) {
            Some((_, list)) => list.push(entry),
            None => by_index.push((account, vec![entry])),
        }
    }
    // `None` (hors roster) après tous les comptes.
    by_index.sort_by_key(|(index, _)| index.unwrap_or(usize::MAX));
    by_index
        .into_iter()
        .map(|(index, rows)| match index {
            Some(index) => AccountGroup {
                key: index.to_string(),
                label: roster
                    .and_then(|roster| roster.account_label(index))
                    .unwrap_or("Compte")
                    .to_string(),
                rows,
            },
            None => AccountGroup {
                key: OTHERS.to_string(),
                label: "Autres personnages".to_string(),
                rows,
            },
        })
        .collect()
}

/// Le nombre de personnages d'un compte, dans le style de celui de l'en-tête de section.
fn count_label(group: &AccountGroup<'_>) -> String {
    format!("{} personnage(s)", group.rows.len())
}

/// L'XP cumulée d'un compte.
fn total_label(group: &AccountGroup<'_>) -> String {
    let total: i64 = group.rows.iter().map(|entry| entry.amount).sum();
    format!("+{}", format::thousands(total))
}

/// L'en-tête repliable d'un compte (même ligne que les jours des autres onglets). Rend `true`
/// s'il est déplié.
fn account_header(
    ui: &mut Ui,
    width: f32,
    section_key: &str,
    group: &AccountGroup<'_>,
    collapsed: &mut HashSet<String>,
) -> bool {
    let key = group_key(section_key, &group.key);
    let open = !collapsed.contains(&key);
    // Le nombre de personnages juste après le nom, le total (bleu) à droite près du chevron.
    if items::noted_day_header(
        ui,
        width,
        &group.label,
        &count_label(group),
        DayTail::Text(&total_label(group)),
        open,
    ) {
        tracing::info!(
            ">>> clic historique.recap.xp.compte {} ({})",
            group.label,
            if open { "replié" } else { "déplié" }
        );
        if !collapsed.remove(&key) {
            collapsed.insert(key);
        }
    }
    let open = !collapsed.contains(&group_key(section_key, &group.key));
    ui.add_space(if open { 4.0 } else { 2.0 });
    open
}

/// Deux comptes côte à côte, chacun sous son titre ; la hauteur est celle de la plus longue
/// colonne.
fn side_by_side(
    ui: &mut Ui,
    width: f32,
    groups: [&AccountGroup<'_>; 2],
    paint: &dyn Fn(&mut Ui, f32, &[&XpTotal]),
) {
    let column = (width - COLUMN_GAP) / 2.0;
    let top = ui.cursor().min;
    let mut height: f32 = 0.0;
    for (index, group) in groups.into_iter().enumerate() {
        let rect = Rect::from_min_size(
            egui::pos2(top.x + index as f32 * (column + COLUMN_GAP), top.y),
            egui::vec2(column, f32::INFINITY),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        column_title(&mut child, column, group);
        paint(&mut child, column, &group.rows);
        height = height.max(child.min_rect().height());
    }
    ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
}

/// Le titre d'une colonne de compte : nom en or suivi du nombre de personnages grisé, total
/// bleu à droite, filet dessous.
fn column_title(ui: &mut Ui, width: f32, group: &AccountGroup<'_>) {
    let (row, _) = ui.allocate_exact_size(egui::vec2(width, 26.0), Sense::hover());
    let painter = ui.painter_at(row);
    let total = painter.text(
        egui::pos2(row.right() - 8.0, row.center().y),
        Align2::RIGHT_CENTER,
        total_label(group),
        text::label_strong_font(ui.ctx(), 13.0),
        tokens::OVERLAY_ACCENT,
    );
    let clipped = painter.with_clip_rect(Rect::from_min_max(
        row.min,
        egui::pos2(total.left() - 8.0, row.bottom()),
    ));
    let name = clipped.text(
        egui::pos2(row.left() + 4.0, row.center().y),
        Align2::LEFT_CENTER,
        &group.label,
        text::label_strong_font(ui.ctx(), 13.0),
        tokens::TEXT_GOLD,
    );
    clipped.text(
        egui::pos2(name.right() + 10.0, row.center().y),
        Align2::LEFT_CENTER,
        count_label(group),
        text::label_font(ui.ctx(), 13.0),
        tokens::OVERLAY_TEXT_MUTED,
    );
    painter.hline(
        row.x_range(),
        row.bottom() - 0.5,
        egui::Stroke::new(1.0, Color32::from_white_alpha(20)),
    );
    ui.add_space(4.0);
}

/// Une ligne de personnage (`xp-list` du site) : portrait de la classe, nom, gain, et une barre
/// proportionnelle au meilleur gain.
fn paint_row(
    ui: &mut Ui,
    width: f32,
    entry: &XpTotal,
    best: i64,
    classes: &HashMap<String, (String, overlay_engine::Gender)>,
    ctx: &HistoryContext<'_>,
) {
    let (row, _) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), Sense::hover());
    if !ui.is_rect_visible(row) {
        return;
    }
    let painter = ui.painter_at(row);
    let line_y = row.top() + 12.0;
    let icon = Rect::from_center_size(
        egui::pos2(row.left() + 4.0 + SECTION_ICON / 2.0, line_y),
        egui::vec2(20.0, 20.0),
    );
    let known = classes.get(&entry.name);
    if let Some(class) = super::super::ally_class(
        ctx,
        &entry.name,
        known.map(|(class, _)| class.as_str()),
        known.map_or(overlay_engine::Gender::M, |(_, gender)| *gender),
    ) {
        super::super::paint_portrait(ui, &painter, icon, class, false, ctx);
    }
    let left = row.left() + 10.0 + SECTION_ICON;
    let gain = painter.text(
        egui::pos2(row.right() - 8.0, line_y),
        Align2::RIGHT_CENTER,
        format!("+{}", format::thousands(entry.amount)),
        text::label_strong_font(ui.ctx(), 13.0),
        // Bleu-gris : de la famille de l'expérience, mais assez désaturé pour se détacher de la
        // barre cyan qu'il côtoie et du total du compte (le jaune kama, essayé d'abord, a été
        // refusé le 2026-11-30 : il disait « kamas », pas « expérience »).
        XP_GAIN,
    );
    painter
        .with_clip_rect(Rect::from_min_max(
            row.min,
            egui::pos2(gain.left() - 8.0, row.bottom()),
        ))
        .text(
            egui::pos2(left, line_y),
            Align2::LEFT_CENTER,
            &entry.name,
            text::label_font(ui.ctx(), 13.0),
            Color32::WHITE,
        );
    let track = Rect::from_min_max(
        egui::pos2(left, row.top() + 24.0),
        egui::pos2(row.right() - 8.0, row.top() + 27.0),
    );
    painter.rect_filled(track, 2.0, Color32::from_white_alpha(14));
    let fill = Rect::from_min_size(
        track.min,
        egui::vec2(
            track.width() * entry.amount as f32 / best as f32,
            track.height(),
        ),
    );
    painter.rect_filled(fill, 2.0, tokens::OVERLAY_ACCENT.gamma_multiply(0.8));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn xp(name: &str, amount: i64) -> XpTotal {
        XpTotal {
            name: name.to_string(),
            amount,
        }
    }

    fn roster() -> RosterIndex {
        RosterIndex::from_settings_json(&json!({"roster": [
            {"id": "a", "label": "", "isDefault": true, "characters": [
                {"name": "Ardoise", "className": "iop", "gender": "f"},
                {"name": "Brindille", "className": "eni", "gender": "m"},
            ]},
            {"id": "b", "label": "Second", "characters": [
                {"name": "Caillou", "className": "sram", "gender": "m"},
            ]},
        ]}))
    }

    #[test]
    fn le_tri_par_defaut_met_le_plus_gros_gain_d_abord_et_se_renverse() {
        let rows = [xp("Brindille", 10), xp("Ardoise", 30), xp("Caillou", 20)];
        let refs: Vec<&XpTotal> = rows.iter().collect();
        let mut filter = XpFilter::default();
        let names = |filter: &XpFilter| -> Vec<String> {
            sorted(&refs, filter)
                .into_iter()
                .map(|e| e.name.clone())
                .collect()
        };
        assert_eq!(names(&filter), ["Ardoise", "Caillou", "Brindille"]);
        filter.reverse = true;
        assert_eq!(names(&filter), ["Brindille", "Caillou", "Ardoise"]);
        filter = XpFilter {
            sort: XpSort::Name,
            ..Default::default()
        };
        assert_eq!(names(&filter), ["Ardoise", "Brindille", "Caillou"]);
        filter.query = "CAI".to_string();
        assert_eq!(names(&filter), ["Caillou"]);
    }

    #[test]
    fn les_personnages_se_rangent_par_compte_les_inconnus_en_dernier() {
        let rows = [
            xp("Inconnu", 50),
            xp("Caillou", 40),
            xp("Ardoise", 30),
            xp("Brindille", 20),
        ];
        let refs: Vec<&XpTotal> = rows.iter().collect();
        let roster = roster();
        let groups = by_account(&refs, Some(&roster));
        let labels: Vec<&str> = groups.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, ["Principal", "Second", "Autres personnages"]);
        assert_eq!(groups[0].rows.len(), 2);
        assert_eq!(
            account_keys("cumul/xp", Some(&roster)),
            [
                "cumul/xp/compte/0",
                "cumul/xp/compte/1",
                "cumul/xp/compte/autres"
            ]
        );
        // Sans roster, un seul groupe : la liste telle quelle.
        assert_eq!(by_account(&refs, None).len(), 1);
    }
}
