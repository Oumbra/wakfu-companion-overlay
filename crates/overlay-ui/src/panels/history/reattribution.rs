//! **Corriger un combattant** — deux menus du clic droit dans le détail d'un combat, comme sur le
//! site :
//!
//! - **la classe d'un allié** (`ClassPickerComponent`) : clic droit sur sa ligne (Alliés) ou sur
//!   sa ligne d'expérience. Grille des 19 classes en petites icônes ou en grands portraits, et le
//!   sexe des portraits. Le choix vaut pour **tous** les combats de ce personnage
//!   (`setManualClass` du site) : `HistoryStore::set_class_override`, appliqué à la lecture ;
//! - **le lanceur d'un sort** (`DamageReassignPickerComponent`) : clic droit sur un sort d'un
//!   combattant déplié, vue Dégâts. Le log ne dit jamais quelle instance a lancé une attaque quand
//!   plusieurs combattants partagent un nom ; l'utilisateur choisit le bon parmi les alliés ou les
//!   ennemis du combat, et le sort le rejoint (`HistoryStore::reassign_spell`).
//!
//! Même mécanique que [`super::corrections`] : les vues demandent l'ouverture ([`open`]), la
//! fenêtre peint le menu par-dessus tout ([`show`]) et relit la base s'il a écrit.

use egui::{Align2, Color32, Rect, Sense, Ui};
use overlay_engine::class_breed::CLASS_PORTRAIT_ORDER;
use overlay_engine::Gender;

use super::corrections::{menu, ACTIVE, BORDER, BRIGHT, FILL};
use super::HistoryContext;
use crate::design::{self, text, tokens, DsIcon};
use crate::remote_icons::RemoteIconTextures;

/// Un combattant vers qui réattribuer un sort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub name: String,
    pub instance_index: i64,
    /// Nom affiché : `#i` en plus quand plusieurs combattants partagent le nom (`displayName`).
    pub label: String,
    pub is_ally: bool,
    pub monster_id: Option<i64>,
    pub class_name: Option<String>,
    pub gender: Gender,
}

/// Une demande d'ouverture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// La classe du personnage `name`.
    Class { name: String, pos: egui::Pos2 },
    /// Le sort `spell` (nom du log) de `from`, dans le combat `fight_id`.
    Spell {
        fight_id: i64,
        spell: String,
        /// Nom du sort affiché dans le titre (celui du référentiel, sinon celui du log).
        spell_label: String,
        from: (String, i64),
        /// Les autres combattants du combat, dans l'ordre de leur liste.
        candidates: Vec<Candidate>,
        pos: egui::Pos2,
    },
}

/// Grille du choix de classe (`ClassPickerMode` du site).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ClassView {
    #[default]
    Icons,
    Portraits,
}

/// Camp montré par le choix du lanceur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Side {
    #[default]
    Ally,
    Enemy,
}

struct Open {
    request: Request,
    view: ClassView,
    gender: Gender,
    side: Side,
}

#[derive(Default)]
pub struct ReattributionState {
    open: Option<Open>,
}

fn request_id() -> egui::Id {
    egui::Id::new("historique-reattribution-demande")
}

fn modal_id() -> egui::Id {
    egui::Id::new("historique-reattribution")
}

/// Demande l'ouverture d'un menu — la fenêtre l'ouvre à la frame suivante.
pub fn open(ctx: &egui::Context, request: Request) {
    match &request {
        Request::Class { name, .. } => tracing::info!(">>> clic historique.classe {name}"),
        Request::Spell { spell, from, .. } => {
            tracing::info!(">>> clic historique.sort {spell} ({} #{})", from.0, from.1)
        }
    }
    ctx.data_mut(|data| data.insert_temp(request_id(), request));
}

/// Le libellé français d'une classe (`CLASS_NAMES.fr`).
pub fn class_label(class_name: &str) -> &str {
    crate::panels::personnages_tab::CLASSES
        .iter()
        .find(|(key, _)| *key == class_name)
        .map_or(class_name, |(_, label)| label)
}

/// Le menu ouvert, s'il y en a un ; rend `true` si la base vient de changer.
pub fn show(
    ui: &Ui,
    state: &mut ReattributionState,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) -> bool {
    if let Some(request) = ui.ctx().data_mut(|data| {
        let request = data.get_temp::<Request>(request_id());
        data.remove::<Request>(request_id());
        request
    }) {
        state.open = Some(Open {
            request,
            view: ClassView::Icons,
            gender: Gender::M,
            side: Side::Ally,
        });
    }
    let Some(open) = state.open.as_mut() else {
        return false;
    };
    let mut changed = false;
    let mut done = false;
    let close = match &open.request {
        Request::Class { name, pos } => {
            let width = match open.view {
                ClassView::Icons => grid_width(ICON_TILE, ICON_GAP),
                ClassView::Portraits => grid_width(PORTRAIT_TILE, PORTRAIT_GAP),
            };
            let mut chosen = None;
            let response = menu(modal_id(), *pos, width).show(ui.ctx(), |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing = egui::vec2(0.0, 8.0);
                class_title_row(ui, width, name, &mut open.view, &mut open.gender);
                chosen = class_grid(ui, open.view, open.gender, ctx);
            });
            if let (Some(class_name), Some(store)) = (chosen, ctx.store) {
                done = true;
                match store.set_class_override(name, class_name, open.gender) {
                    Ok(()) => {
                        tracing::info!("[historique] classe de {name} : {class_name}");
                        changed = true;
                    }
                    Err(err) => tracing::warn!(%err, "historique : classe non enregistrée"),
                }
            }
            response.should_close() || response.backdrop_response.secondary_clicked()
        }
        Request::Spell {
            fight_id,
            spell,
            spell_label,
            from,
            candidates,
            pos,
        } => {
            let mut chosen = None;
            let response = menu(modal_id(), *pos, SPELL_WIDTH).show(ui.ctx(), |ui| {
                ui.set_width(SPELL_WIDTH);
                ui.spacing_mut().item_spacing = egui::vec2(0.0, 8.0);
                spell_title_row(ui, spell_label, &mut open.side);
                let shown: Vec<&Candidate> = candidates
                    .iter()
                    .filter(|candidate| candidate.is_ally == (open.side == Side::Ally))
                    .collect();
                chosen = candidate_list(ui, &shown, ctx, textures);
            });
            if let (Some(to), Some(store)) = (chosen, ctx.store) {
                done = true;
                match store.reassign_spell(
                    *fight_id,
                    spell,
                    (&from.0, from.1),
                    (&to.name, to.instance_index),
                ) {
                    Ok(moved) => {
                        tracing::info!(
                            "[historique] sort {spell} : {} #{} -> {} #{}",
                            from.0,
                            from.1,
                            to.name,
                            to.instance_index
                        );
                        changed = moved;
                    }
                    Err(err) => tracing::warn!(%err, "historique : sort non réattribué"),
                }
            }
            response.should_close() || response.backdrop_response.secondary_clicked()
        }
    };
    if close || done {
        state.open = None;
    }
    changed
}

/// Tuile de la grille d'icônes (`.class-picker-item` : 34 px, écart 6), à l'échelle de la fenêtre.
const ICON_TILE: f32 = 36.0;
const ICON_GAP: f32 = 6.0;
/// Tuile de la grille de portraits (`.class-picker-item-portrait` : 72 px, portrait de 64, écart 8).
const PORTRAIT_TILE: f32 = 72.0;
const PORTRAIT_GAP: f32 = 8.0;
const PORTRAIT_IMAGE: f32 = 64.0;
const COLUMNS: usize = 6;
/// Largeur du choix du lanceur (`.damage-reassign-picker` : 260 px, à l'échelle de la fenêtre).
const SPELL_WIDTH: f32 = 280.0;
/// Une ligne de la liste des combattants, et la hauteur au-delà de laquelle elle défile
/// (`.damage-reassign-list` : `max-height: 260px`).
const ROW_HEIGHT: f32 = 34.0;
const LIST_MAX_HEIGHT: f32 = 278.0;
/// Les switches du titre (`.icon-switch` : 32 px de haut ; 44 et 52 px de large).
const SWITCH_HEIGHT: f32 = 30.0;
const MODE_SWITCH_WIDTH: f32 = 48.0;
const PAIR_SWITCH_WIDTH: f32 = 56.0;

fn grid_width(tile: f32, gap: f32) -> f32 {
    COLUMNS as f32 * tile + (COLUMNS - 1) as f32 * gap
}

/// Le titre en capitales bleues, à gauche, tronqué par « … » au besoin (`.class-picker-title`,
/// `text-overflow: ellipsis`).
fn paint_title(ui: &Ui, rect: Rect, label: &str) {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &label.to_uppercase(),
        0.0,
        egui::TextFormat {
            font_id: text::label_strong_font(ui.ctx(), 12.5),
            color: tokens::OVERLAY_ACCENT,
            extra_letter_spacing: 0.5,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: rect.width(),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.painter().layout_job(job);
    let pos = egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    ui.painter()
        .with_clip_rect(rect)
        .galley(pos, galley, tokens::OVERLAY_ACCENT);
}

/// « CLASSE DE … », puis les switches petites icônes / grands portraits et ♂ / ♀.
fn class_title_row(ui: &mut Ui, width: f32, name: &str, view: &mut ClassView, gender: &mut Gender) {
    let (row, _) = ui.allocate_exact_size(egui::vec2(width, SWITCH_HEIGHT), Sense::hover());
    let gap = 6.0;
    let gender_rect = Rect::from_min_size(
        egui::pos2(row.right() - PAIR_SWITCH_WIDTH, row.top()),
        egui::vec2(PAIR_SWITCH_WIDTH, SWITCH_HEIGHT),
    );
    let view_rect = Rect::from_min_size(
        egui::pos2(gender_rect.left() - gap - MODE_SWITCH_WIDTH, row.top()),
        egui::vec2(MODE_SWITCH_WIDTH, SWITCH_HEIGHT),
    );
    ui.put(
        view_rect,
        design::switch(view)
            .slot(ClassView::Icons, "Petites icônes")
            .icon(DsIcon::GridSquares)
            .slot(ClassView::Portraits, "Grands portraits")
            .icon(DsIcon::Person)
            .variant(design::SwitchVariant::FirstPlan)
            .width(MODE_SWITCH_WIDTH)
            .height(SWITCH_HEIGHT)
            .log_name("historique.classe.affichage"),
    );
    ui.put(
        gender_rect,
        design::switch(gender)
            .slot(Gender::M, "Afficher les icônes masculines")
            .icon(DsIcon::Male)
            .slot(Gender::F, "Afficher les icônes féminines")
            .icon(DsIcon::Female)
            .variant(design::SwitchVariant::FirstPlan)
            .width(PAIR_SWITCH_WIDTH)
            .height(SWITCH_HEIGHT)
            .log_name("historique.classe.sexe"),
    );
    let title = Rect::from_min_max(row.min, egui::pos2(view_rect.left() - 10.0, row.bottom()));
    paint_title(ui, title, &format!("Classe de {name}"));
}

/// La grille des 19 classes ; rend la classe cliquée.
fn class_grid(
    ui: &mut Ui,
    view: ClassView,
    gender: Gender,
    ctx: &HistoryContext<'_>,
) -> Option<&'static str> {
    let (tile, gap, height) = match view {
        ClassView::Icons => (ICON_TILE, ICON_GAP, ICON_TILE),
        ClassView::Portraits => (PORTRAIT_TILE, PORTRAIT_GAP, PORTRAIT_TILE + 20.0),
    };
    let rows = CLASS_PORTRAIT_ORDER.len().div_ceil(COLUMNS);
    let (grid, _) = ui.allocate_exact_size(
        egui::vec2(
            grid_width(tile, gap),
            rows as f32 * height + (rows - 1) as f32 * gap,
        ),
        Sense::hover(),
    );
    let mut chosen = None;
    for (index, &class_name) in CLASS_PORTRAIT_ORDER.iter().enumerate() {
        let (column, line) = (index % COLUMNS, index / COLUMNS);
        let rect = Rect::from_min_size(
            grid.min + egui::vec2(column as f32 * (tile + gap), line as f32 * (height + gap)),
            egui::vec2(tile, height),
        );
        let label = class_label(class_name);
        let mut response = ui
            .interact(rect, ui.id().with(("classe", class_name)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if view == ClassView::Icons {
            response = response.on_hover_text(label);
        }
        let painter = ui.painter_at(rect.expand(1.0));
        let (fill, border) = if response.hovered() {
            (ACTIVE, tokens::OVERLAY_ACCENT)
        } else {
            (FILL, BORDER)
        };
        let radius = if view == ClassView::Icons { 4.0 } else { 6.0 };
        painter.rect_filled(rect, radius, fill);
        painter.rect_stroke(
            rect,
            radius,
            egui::Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
        match view {
            ClassView::Icons => {
                let image = rect.shrink(4.0);
                if let Some(texture) = ctx
                    .portraits
                    .and_then(|atlas| atlas.texture(class_name, gender, false))
                {
                    painter.image(texture.id(), image, full_uv(), Color32::WHITE);
                }
            }
            ClassView::Portraits => {
                let image = Rect::from_min_size(
                    egui::pos2(rect.center().x - PORTRAIT_IMAGE / 2.0, rect.top() + 4.0),
                    egui::vec2(PORTRAIT_IMAGE, PORTRAIT_IMAGE),
                );
                let texture = ctx
                    .avatars
                    .and_then(|atlas| atlas.texture(class_name, gender, false))
                    .or_else(|| {
                        ctx.portraits
                            .and_then(|atlas| atlas.texture(class_name, gender, false))
                    });
                if let Some(texture) = texture {
                    painter.image(texture.id(), image, full_uv(), Color32::WHITE);
                }
                let caption = Rect::from_min_max(
                    egui::pos2(rect.left() + 3.0, image.bottom() + 2.0),
                    egui::pos2(rect.right() - 3.0, rect.bottom() - 2.0),
                );
                painter.with_clip_rect(caption).text(
                    caption.center(),
                    Align2::CENTER_CENTER,
                    label,
                    text::label_font(ui.ctx(), 11.0),
                    BRIGHT,
                );
            }
        }
        if response.clicked() {
            tracing::info!(">>> clic historique.classe.choix {class_name}");
            chosen = Some(class_name);
        }
    }
    chosen
}

fn full_uv() -> Rect {
    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0))
}

/// « RÉATTRIBUER … », puis le switch Alliés / Ennemis.
fn spell_title_row(ui: &mut Ui, spell_label: &str, side: &mut Side) {
    let (row, _) = ui.allocate_exact_size(egui::vec2(SPELL_WIDTH, SWITCH_HEIGHT), Sense::hover());
    let switch_rect = Rect::from_min_size(
        egui::pos2(row.right() - PAIR_SWITCH_WIDTH, row.top()),
        egui::vec2(PAIR_SWITCH_WIDTH, SWITCH_HEIGHT),
    );
    ui.put(
        switch_rect,
        design::switch(side)
            .slot(Side::Ally, "Alliés")
            .icon(DsIcon::Allies)
            .slot(Side::Enemy, "Ennemis")
            .icon(DsIcon::Enemies)
            .variant(design::SwitchVariant::FirstPlan)
            .width(PAIR_SWITCH_WIDTH)
            .height(SWITCH_HEIGHT)
            .log_name("historique.sort.camp"),
    );
    let title = Rect::from_min_max(row.min, egui::pos2(switch_rect.left() - 10.0, row.bottom()));
    paint_title(ui, title, &format!("Réattribuer {spell_label}"));
}

/// Les combattants du camp choisi (`.damage-reassign-list`) ; rend celui qui est cliqué.
fn candidate_list<'a>(
    ui: &mut Ui,
    candidates: &[&'a Candidate],
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) -> Option<&'a Candidate> {
    if candidates.is_empty() {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(SPELL_WIDTH, 30.0), Sense::hover());
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Aucune autre entité disponible.",
            text::label_font(ui.ctx(), 12.5),
            tokens::OVERLAY_TEXT_MUTED,
        );
        return None;
    }
    let mut chosen = None;
    // La hauteur voulue, imposée : sans elle la zone garde celle de la liste de l'autre camp.
    let wanted = (candidates.len() as f32 * (ROW_HEIGHT + 4.0) - 4.0).min(LIST_MAX_HEIGHT);
    egui::ScrollArea::vertical()
        .id_salt(("historique-reattribution-liste", candidates.len()))
        .max_height(LIST_MAX_HEIGHT)
        .min_scrolled_height(wanted)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 4.0);
            for &candidate in candidates {
                let (row, response) =
                    ui.allocate_exact_size(egui::vec2(SPELL_WIDTH, ROW_HEIGHT), Sense::click());
                let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                let painter = ui.painter_at(row);
                let (fill, border) = if response.hovered() {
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
                let icon = Rect::from_center_size(
                    egui::pos2(row.left() + 9.0 + 11.0, row.center().y),
                    egui::vec2(22.0, 22.0),
                );
                let class = if candidate.is_ally {
                    super::ally_class(
                        ctx,
                        &candidate.name,
                        candidate.class_name.as_deref(),
                        candidate.gender,
                    )
                } else {
                    None
                };
                let painted = class.is_some_and(|class| {
                    super::paint_portrait(ui, &painter, icon, class, false, ctx)
                });
                if painted {
                    // Portrait de classe peint.
                } else if let Some(monster) = ctx
                    .catalog
                    .find_monster_icon(&candidate.name, candidate.monster_id)
                {
                    super::paint_remote_icon(
                        ui,
                        &painter,
                        icon,
                        &monster,
                        ctx.remote_icons,
                        textures,
                    );
                } else {
                    super::paint_icon(
                        ui,
                        &painter,
                        icon.center(),
                        DsIcon::UnknownEntity,
                        15.0,
                        Color32::WHITE,
                    );
                }
                let name_rect = Rect::from_min_max(
                    egui::pos2(icon.right() + 8.0, row.top()),
                    egui::pos2(row.right() - 8.0, row.bottom()),
                );
                painter.with_clip_rect(name_rect).text(
                    name_rect.left_center(),
                    Align2::LEFT_CENTER,
                    &candidate.label,
                    text::label_font(ui.ctx(), 13.0),
                    BRIGHT,
                );
                if response.clicked() {
                    chosen = Some(candidate);
                }
            }
        });
    chosen
}
