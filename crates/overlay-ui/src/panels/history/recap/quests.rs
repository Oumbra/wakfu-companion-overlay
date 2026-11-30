//! **Quêtes et exploits du Récap** (2026-11-30, maquette validée) — deux sections dépliées sous le
//! butin et le pacte : chaque quête réussie dans la période (une répétable compte à chaque fois),
//! puis chaque exploit débloqué, avec les personnages qui les ont réussis. Un seul sélecteur
//! Az / Nb / Type, celui du butin des combats, range les deux (re-cliquer la case choisie inverse
//! l'ordre).
//!
//! La source est la table locale `quest_completions` (`HistoryStore::period_quests`) ; le type du
//! référentiel embarqué (`QuestIndex`) range chaque ligne en quête ou en exploit. Le compte est
//! exact même sans le nom du personnage ; les portraits n'apparaissent que pour les réussites
//! attribuées.

use std::collections::HashMap;

use egui::{Align2, Color32, Pos2, Rect, Sense, Ui, Vec2};
use overlay_engine::roster::normalize_wakfu_name;
use overlay_engine::{QuestEntry, QuestIndex};
use overlay_history::QuestTally;

use super::super::{format, HistoryContext};
use super::{section_header, section_header_with, Fold};
use crate::design::{text, tokens, DsIcon};
use crate::remote_icons::RemoteIconTextures;

/// L'ordre des deux sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuestSort {
    Name,
    /// Les plus souvent réussies d'abord — le défaut.
    #[default]
    Count,
    /// Par type, puis par chemin.
    Kind,
}

/// Le tri choisi et son sens.
#[derive(Debug, Clone, Copy, Default)]
pub struct QuestOrder {
    pub sort: QuestSort,
    pub reverse: bool,
}

const ROW_H: f32 = 40.0;
const ICON: f32 = 28.0;
const PORTRAIT: f32 = 22.0;
const PORTRAITS_SHOWN: usize = 3;
const SWITCH_WIDTH: f32 = 96.0;
const SWITCH_TEXT: f32 = 11.0;
const ROW_FILL: Color32 = Color32::from_rgb(0x18, 0x18, 0x18);
const ROW_BORDER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
const PATH: Color32 = Color32::from_rgb(0xa9, 0xae, 0xb2);

/// Une ligne prête à peindre.
struct Line<'a> {
    tally: &'a QuestTally,
    entry: Option<&'a QuestEntry>,
}

impl Line<'_> {
    fn name(&self) -> String {
        self.entry
            .map(|e| e.name.clone())
            .unwrap_or_else(|| format!("Quête n° {}", self.tally.quest_id))
    }
}

/// Les réussites de quêtes (hors exploits) de la période — la case « Quêtes » du bandeau.
pub fn quest_total(tallies: &[QuestTally]) -> u32 {
    let index = QuestIndex::embedded();
    tallies
        .iter()
        .filter(|t| !index.get(t.quest_id).is_some_and(|e| e.kind.is_exploit()))
        .map(|t| t.count)
        .sum()
}

/// Les deux sections : quêtes, puis exploits débloqués.
#[allow(clippy::too_many_arguments)]
pub fn sections(
    ui: &mut Ui,
    width: f32,
    tallies: &[QuestTally],
    order: &mut QuestOrder,
    collapsed: &mut std::collections::HashSet<String>,
    classes: &HashMap<String, (String, overlay_engine::Gender)>,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) {
    let index = QuestIndex::embedded();
    let (mut exploits, mut quests): (Vec<Line>, Vec<Line>) = tallies
        .iter()
        .map(|tally| Line {
            tally,
            entry: index.get(tally.quest_id),
        })
        .partition(|line| line.entry.is_some_and(|e| e.kind.is_exploit()));
    sort(&mut quests, *order);
    sort(&mut exploits, *order);

    let total: u32 = quests.iter().map(|l| l.tally.count).sum();
    let tail = if quests.is_empty() {
        String::new()
    } else {
        format!(
            "{} réussite(s) · {} quête(s)",
            format::thousands(i64::from(total)),
            quests.len()
        )
    };
    // Le tri vit sur la ligne de l'en-tête, près du chevron, dès qu'il y a de quoi trier.
    let mut place_switch =
        |ui: &mut Ui, right_center: egui::Pos2| sort_switch(ui, right_center, order);
    let trailing: Option<super::HeaderTrailing<'_>> = if quests.is_empty() {
        None
    } else {
        Some(&mut place_switch)
    };
    if section_header_with(
        ui,
        width,
        DsIcon::Book,
        tokens::TEXT_GOLD,
        "Quêtes",
        &tail,
        Fold::new(collapsed, "cumul/quetes"),
        trailing,
    ) {
        ui.add_space(HEADER_GAP);
        if quests.is_empty() {
            super::empty_line(ui, width, "Aucune quête réussie sur cette période.");
        }
        for line in &quests {
            row(ui, width, line, true, classes, ctx, textures);
            ui.add_space(4.0);
        }
    }

    ui.add_space(12.0);
    let total: u32 = exploits.iter().map(|l| l.tally.count).sum();
    let tail = if exploits.is_empty() {
        String::new()
    } else {
        format!(
            "{} déblocage(s) · {} exploit(s)",
            format::thousands(i64::from(total)),
            exploits.len()
        )
    };
    if section_header(
        ui,
        width,
        DsIcon::Trophy,
        tokens::TEXT_GOLD,
        "Exploits débloqués",
        &tail,
        Fold::new(collapsed, "cumul/exploits"),
    ) {
        ui.add_space(HEADER_GAP);
        if exploits.is_empty() {
            super::empty_line(ui, width, "Aucun exploit débloqué sur cette période.");
        }
        for line in &exploits {
            row(ui, width, line, false, classes, ctx, textures);
            ui.add_space(4.0);
        }
    }
}

/// Jeu entre l'en-tête d'une section (Quêtes, Exploits) et sa première ligne : l'interrupteur de
/// tri posé sur la ligne de l'en-tête des Quêtes touchait presque la première quête (2026-11-30).
/// Le même pour les deux sections, pour qu'elles se lisent de la même façon.
const HEADER_GAP: f32 = 6.0;

fn sort(lines: &mut [Line<'_>], order: QuestOrder) {
    let key = |line: &Line<'_>| normalize_wakfu_name(&line.name());
    match order.sort {
        QuestSort::Name => lines.sort_by_key(key),
        QuestSort::Count => lines.sort_by(|a, b| {
            b.tally
                .count
                .cmp(&a.tally.count)
                .then_with(|| key(a).cmp(&key(b)))
        }),
        QuestSort::Kind => lines.sort_by(|a, b| {
            let kind = |line: &Line<'_>| {
                line.entry.map_or((String::new(), String::new()), |e| {
                    (e.kind.label().to_string(), normalize_wakfu_name(&e.path))
                })
            };
            kind(a).cmp(&kind(b)).then_with(|| key(a).cmp(&key(b)))
        }),
    }
    if order.reverse {
        lines.reverse();
    }
}

/// Le sélecteur Az / Nb / Type, posé à gauche de `right_center` (sur la ligne de l'en-tête des
/// quêtes). Rend la gauche de la place occupée.
fn sort_switch(ui: &mut Ui, right_center: egui::Pos2, order: &mut QuestOrder) -> f32 {
    let tip = |mode: QuestSort, label: &str| {
        if order.sort == mode {
            format!("{label} {}", if order.reverse { "▲" } else { "▼" })
        } else {
            label.to_string()
        }
    };
    let (name_tip, count_tip, kind_tip) = (
        tip(QuestSort::Name, "Nom"),
        tip(QuestSort::Count, "Nombre de réussites"),
        tip(QuestSort::Kind, "Type"),
    );
    let before = order.sort;
    let switch = super::super::switch(&mut order.sort)
        .text_size(SWITCH_TEXT)
        .width(SWITCH_WIDTH)
        .slot(QuestSort::Name, name_tip)
        .glyph("Az")
        .slot(QuestSort::Count, count_tip)
        .glyph("Nb")
        .slot(QuestSort::Kind, kind_tip)
        .icon(DsIcon::Book)
        .reclickable(true)
        .log_name("historique.recap.quetes.tri");
    let rect = Align2::RIGHT_CENTER.anchor_size(right_center, switch.desired_size());
    if ui.put(rect, switch).changed() {
        order.reverse = order.sort == before && !order.reverse;
    }
    rect.left()
}

/// Une ligne : icône, nom et chemin, type, portraits, « ×n ».
fn row(
    ui: &mut Ui,
    width: f32,
    line: &Line<'_>,
    show_kind: bool,
    classes: &HashMap<String, (String, overlay_engine::Gender)>,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW_H), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        4.0,
        ROW_FILL,
        egui::Stroke::new(1.0, ROW_BORDER),
        egui::StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 8.0 + ICON / 2.0, rect.center().y),
        Vec2::splat(ICON),
    );
    let painted = line
        .entry
        .and_then(|e| e.icon.icon_ref())
        .and_then(|icon| {
            super::super::paint_remote_icon(
                ui,
                &painter,
                icon_rect,
                &icon,
                ctx.remote_icons,
                textures,
            )
        })
        .is_some();
    if !painted {
        super::super::paint_icon(
            ui,
            &painter,
            icon_rect.center(),
            if show_kind {
                DsIcon::Book
            } else {
                DsIcon::Trophy
            },
            ICON * 0.8,
            Color32::WHITE,
        );
    }

    // À droite : le compte, puis les portraits.
    let count = painter.text(
        Pos2::new(rect.right() - 10.0, rect.center().y),
        Align2::RIGHT_CENTER,
        format!("×{}", format::thousands(i64::from(line.tally.count))),
        text::label_strong_font(ui.ctx(), 14.0),
        tokens::TEXT_GOLD,
    );
    let mut x = count.left() - 12.0;
    let named: Vec<&(String, u32)> = line.tally.characters.iter().collect();
    let hidden = named.len().saturating_sub(PORTRAITS_SHOWN);
    let extra = if named.is_empty() {
        Some("non attribuée".to_string())
    } else if hidden > 0 {
        Some(format!("+{hidden}"))
    } else {
        None
    };
    if let Some(extra) = extra {
        let galley = painter.text(
            Pos2::new(x, rect.center().y),
            Align2::RIGHT_CENTER,
            extra,
            text::label_font(ui.ctx(), 12.0),
            tokens::OVERLAY_TEXT_MUTED,
        );
        x = galley.left() - 6.0;
    }
    let shown: Vec<&&(String, u32)> = named.iter().take(PORTRAITS_SHOWN).collect();
    for (name, _) in shown.iter().rev().map(|n| (&n.0, n.1)) {
        let portrait = Rect::from_min_size(
            Pos2::new(x - PORTRAIT, rect.center().y - PORTRAIT / 2.0),
            Vec2::splat(PORTRAIT),
        );
        let known = classes.get(name.as_str());
        if let Some(class) = super::super::ally_class(
            ctx,
            name,
            known.map(|(class, _)| class.as_str()),
            known.map_or(overlay_engine::Gender::M, |(_, gender)| *gender),
        ) {
            super::super::paint_portrait(ui, &painter, portrait, class, false, ctx);
        }
        x = portrait.left() - 3.0;
    }
    let right_limit = x - 8.0;

    // Le type, en pastille, avant les portraits.
    let mut text_right = right_limit;
    if show_kind {
        if let Some(entry) = line.entry {
            let galley = painter.layout_no_wrap(
                entry.kind.label().to_string(),
                text::label_font(ui.ctx(), 11.0),
                tokens::OVERLAY_TEXT_MUTED,
            );
            let chip = Rect::from_min_max(
                Pos2::new(right_limit - galley.size().x - 12.0, rect.center().y - 9.0),
                Pos2::new(right_limit, rect.center().y + 9.0),
            );
            painter.rect_stroke(
                chip,
                9.0,
                egui::Stroke::new(1.0, Color32::from_white_alpha(40)),
                egui::StrokeKind::Inside,
            );
            painter.galley(
                chip.center() - galley.size() / 2.0,
                galley,
                tokens::OVERLAY_TEXT_MUTED,
            );
            text_right = chip.left() - 8.0;
        }
    }

    // Nom et chemin, coupés avant ce qui suit.
    let left = icon_rect.right() + 10.0;
    let available = (text_right - left).max(20.0);
    let name = truncated(
        &painter,
        &line.name(),
        text::label_strong_font(ui.ctx(), 13.0),
        Color32::WHITE,
        available,
    );
    let path = truncated(
        &painter,
        line.entry.map_or("", |e| e.path.as_str()),
        text::label_font(ui.ctx(), 11.0),
        PATH,
        available,
    );
    let top = rect.center().y - (name.size().y + path.size().y + 1.0) / 2.0;
    painter.galley(Pos2::new(left, top), name.clone(), Color32::WHITE);
    painter.galley(Pos2::new(left, top + name.size().y + 1.0), path, PATH);

    // Le détail par personnage, au survol.
    if !line.tally.characters.is_empty() || line.tally.unattributed > 0 {
        response.on_hover_ui(|ui| {
            for (name, count) in &line.tally.characters {
                ui.label(format!("{name} ×{count}"));
            }
            if line.tally.unattributed > 0 {
                ui.label(format!("Non attribuées ×{}", line.tally.unattributed));
            }
        });
    }
}

fn truncated(
    painter: &egui::Painter,
    text: &str,
    font: egui::FontId,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}
