//! **Suivi des quêtes par-dessus le jeu** (2026-11-30, maquette « Overlay C » validée) — une
//! quête à la fois, les personnages du compte en cours qui ne l'ont pas encore réussie.
//!
//! - **Largeur fixe** ([`WIDTH`]) quel que soit le contenu : nom trop long coupé par « … »,
//!   8 portraits au plus ([`MAX_PORTRAITS`]) ; les autres « à faire » sont comptés dans le badge
//!   doré, les réussis dans le badge vert.
//! - **En-tête identique** en mode complet et compact : icône, nom (vert quand tous ont réussi),
//!   badge « réussis/total ⌄ » qui ouvre la liste des quêtes suivies, pagination « ‹ 1/4 › ».
//! - **Ligne du bas** (mode complet) : portraits, badges, chevron ︿ vers le mode compact ; ou
//!   « Tous les personnages ont réussi la quête. » ; ou le choix des personnages quand une
//!   réussite n'a pas pu être attribuée seule (« Plus tard » / « Valider »).
//! - **Déplaçable** comme la bande Récap : au survol, un cadenas et « Replacer à l'emplacement
//!   d'origine » au-dessus du bloc ; déverrouillé, on le fait glisser.
//!
//! Le panneau ne modifie rien lui-même : il rend des [`QuestAction`] que l'hôte applique au suivi
//! (`overlay_ui::quest_host`).

use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use overlay_engine::{Gender, PendingSuccess, QuestEntry};

use crate::design::{self, DesignSystem, DsIcon};
use crate::portraits::PortraitAtlas;
use crate::remote_icons::{RemoteIconStore, RemoteIconTextures};

use super::drag::PanelDrag;

/// Largeur du bloc, en points — fixe (retour utilisateur du 2026-11-30).
pub const WIDTH: f32 = 480.0;
/// Hauteur réservée au-dessus du bloc pour les onglets du cadenas et du replacement.
pub const TAB_RESERVE: f32 = 20.0;
/// Hauteur de la fenêtre à sa création, avant la première mesure : réserve, en-tête et portraits.
pub const INITIAL_HEIGHT: f32 = TAB_RESERVE + 8.0 + 26.0 + 8.0 + 8.0 + 34.0;
/// Portraits au plus sur la ligne du bas.
pub const MAX_PORTRAITS: usize = 8;

const PAD_X: f32 = 10.0;
const PAD_Y: f32 = 8.0;
const GAP: f32 = 8.0;
const HEADER_H: f32 = 26.0;
const PORTRAIT: f32 = 34.0;
const PORTRAIT_GAP: f32 = 4.0;
const MENU_ROW_H: f32 = 30.0;
const CHIP_H: f32 = 32.0;

const BG: Color32 = Color32::from_rgba_premultiplied(17, 19, 20, 235);
const NAME: Color32 = Color32::from_rgb(0xf6, 0xec, 0xd2);
const TEXT: Color32 = Color32::from_rgb(0xee, 0xf0, 0xee);
const MUTED: Color32 = Color32::from_rgb(0xcf, 0xd6, 0xd2);
const GREEN_TEXT: Color32 = Color32::from_rgb(0x9f, 0xe0, 0xa9);
const GREEN_BG: Color32 = Color32::from_rgb(0x24, 0x39, 0x2a);
const GREEN_BORDER: Color32 = Color32::from_rgb(0x3f, 0x7a, 0x4a);
const GOLD_TEXT: Color32 = Color32::from_rgb(0xf0, 0xd2, 0x7a);
const GOLD_BG: Color32 = Color32::from_rgb(0x3a, 0x31, 0x20);
const GOLD_BORDER: Color32 = Color32::from_rgb(0x8a, 0x74, 0x42);
const GOLD_RING: Color32 = Color32::from_rgb(0xc9, 0xa9, 0x5c);
const AMBER: Color32 = Color32::from_rgb(0xf0, 0xa3, 0x3c);
const BADGE_BG: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 20);
const BADGE_BORDER: Color32 = Color32::from_rgb(0x4a, 0x54, 0x59);
const NAV_BG: Color32 = Color32::from_rgb(0x1d, 0x3e, 0x46);
const NAV_BORDER: Color32 = Color32::from_rgb(0x2f, 0x66, 0x70);
const MENU_BG: Color32 = Color32::from_rgb(0x1b, 0x20, 0x23);
const MENU_SELECTED: Color32 = Color32::from_rgb(0x2c, 0x3a, 0x3e);
const TAB_BG: Color32 = Color32::from_rgb(0x12, 0x14, 0x16);

/// Un personnage du compte en cours.
#[derive(Debug, Clone)]
pub struct QuestCharacter {
    pub name: String,
    pub class_name: String,
    pub gender: Gender,
    pub validated: bool,
}

/// Une quête suivie, telle que la liste du badge la montre.
#[derive(Debug, Clone)]
pub struct QuestMenuEntry<'a> {
    pub id: i64,
    pub entry: Option<&'a QuestEntry>,
    pub done: usize,
    pub total: usize,
}

/// Ce que le panneau affiche.
pub struct QuestView<'a> {
    /// Les quêtes suivies, dans l'ordre de la pagination ; jamais vide.
    pub quests: Vec<QuestMenuEntry<'a>>,
    pub current: usize,
    /// Les personnages du compte en cours, avec leur état pour la quête affichée.
    pub characters: Vec<QuestCharacter>,
    /// La réussite en attente d'un choix, pour la quête affichée.
    pub pending: Option<&'a PendingSuccess>,
    /// Le joueur a remis ce choix à plus tard (pastille ambre).
    pub pending_deferred: bool,
}

/// Ce que le panneau sait de lui-même par l'hôte.
#[derive(Debug, Clone, Copy, Default)]
pub struct QuestChrome {
    pub locked: bool,
    pub compact: bool,
    /// Le bloc a été déplacé : l'onglet de replacement n'apparaît qu'alors.
    pub moved: bool,
}

/// Les dépendances de peinture.
pub struct QuestDeps<'a> {
    pub portraits: &'a PortraitAtlas,
    pub remote_icons: &'a RemoteIconStore,
    pub remote_icon_textures: &'a mut RemoteIconTextures,
}

/// Un geste du joueur, appliqué par l'hôte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestAction {
    /// Quête précédente (`-1`) ou suivante (`+1`).
    Step(isize),
    /// Une quête de la liste du badge.
    Select(usize),
    SetCompact(bool),
    /// Valide à la main un personnage (clic sur son portrait).
    Validate(String),
    /// Le choix de la réussite en attente : ces personnages.
    ResolvePending(Vec<String>),
    /// « Plus tard ».
    DeferPending,
    /// Clic sur la pastille ambre : rouvrir le choix.
    ReopenPending,
}

/// Ce qui remonte à l'hôte.
#[derive(Debug, Default)]
pub struct QuestOutcome {
    /// Hauteur occupée, réserve des onglets comprise — l'hôte ajuste sa fenêtre.
    pub height: f32,
    pub actions: Vec<QuestAction>,
    pub drag: PanelDrag,
    pub toggle_lock: bool,
    pub restore_requested: bool,
}

/// Peint le bloc et rend les gestes du joueur.
pub fn show(
    ui: &mut Ui,
    view: &QuestView<'_>,
    chrome: QuestChrome,
    deps: &mut QuestDeps<'_>,
) -> QuestOutcome {
    let mut outcome = QuestOutcome::default();
    let design = DesignSystem::get(ui.ctx());
    let origin = ui.max_rect().min;
    let menu_id = ui.id().with("quest-menu");
    let choice_id = ui.id().with("quest-choice");
    // Une seule quête suivie : ni pagination, ni liste déroulante (2026-12-01).
    let multi = view.quests.len() > 1;
    let mut menu_open = multi && ui.data(|d| d.get_temp::<bool>(menu_id)).unwrap_or(false);
    let Some(current) = view.quests.get(view.current) else {
        return outcome;
    };

    // Hauteur du bloc, calculée avant de peindre le fond.
    let asking = view.pending.is_some() && !view.pending_deferred && !chrome.compact;
    let all_done = !view.characters.is_empty() && view.characters.iter().all(|c| c.validated);
    let mut height = PAD_Y + HEADER_H + PAD_Y;
    if menu_open {
        height += GAP + 8.0 + MENU_ROW_H * view.quests.len() as f32;
    }
    let choice_layout = view.pending.map(|pending| choice_rows(ui, pending));
    if !chrome.compact {
        height += GAP;
        height += match (&choice_layout, asking) {
            (Some(rows), true) => 18.0 + 6.0 + rows.height,
            _ => PORTRAIT,
        };
    }
    let block = Rect::from_min_size(
        origin + Vec2::new(0.0, TAB_RESERVE),
        Vec2::new(WIDTH, height),
    );
    outcome.height = TAB_RESERVE + height;

    // Fond, saisissable quand le bloc est déverrouillé.
    let background = ui.interact(block, ui.id().with("quest-block"), Sense::click_and_drag());
    if !chrome.locked {
        outcome.drag = super::drag::from_response(ui, &background);
    }
    let painter = ui.painter().clone();
    painter.rect_filled(block, CornerRadius::same(6), BG);
    if !chrome.locked {
        painter.rect_stroke(
            block,
            CornerRadius::same(6),
            Stroke::new(1.0, GOLD_RING.gamma_multiply(0.6)),
            egui::StrokeKind::Inside,
        );
    }

    // Onglets du survol : cadenas et replacement.
    let window = Rect::from_min_size(origin, Vec2::new(WIDTH, outcome.height));
    if ui.rect_contains_pointer(window) || background.dragged() {
        let lock_rect = Rect::from_min_size(origin, Vec2::new(22.0, TAB_RESERVE));
        let undo_rect = lock_rect.translate(Vec2::new(24.0, 0.0));
        let (lock_icon, lock_tip) = if chrome.locked {
            (DsIcon::Lock, "Déverrouiller pour déplacer")
        } else {
            (DsIcon::LockOpen, "Verrouiller la position")
        };
        if tab(ui, &design, lock_rect, lock_icon, lock_tip, "quest-lock") {
            outcome.toggle_lock = true;
        }
        if chrome.moved
            && tab(
                ui,
                &design,
                undo_rect,
                DsIcon::Undo,
                "Replacer à l'emplacement d'origine",
                "quest-undo",
            )
        {
            outcome.restore_requested = true;
        }
    }

    // En-tête.
    let inner_left = block.left() + PAD_X;
    let inner_right = block.right() - PAD_X;
    let header = Rect::from_min_max(
        Pos2::new(inner_left, block.top() + PAD_Y),
        Pos2::new(inner_right, block.top() + PAD_Y + HEADER_H),
    );
    let mut right = header.right();
    if chrome.compact {
        let rect = Rect::from_center_size(
            Pos2::new(right - 12.0, header.center().y),
            Vec2::splat(24.0),
        );
        let response = ui
            .interact(rect, ui.id().with("quest-expand"), Sense::click())
            .on_hover_text("Afficher les portraits");
        paint_chevron(&painter, &design, rect, false, response.hovered());
        if response.clicked() {
            outcome.actions.push(QuestAction::SetCompact(false));
        }
        right -= 24.0 + 6.0;
    }
    // Pagination « ‹ n/N › », seulement à partir de deux quêtes suivies.
    let name_limit = if multi {
        pagination(ui, &painter, view, header, right, &mut outcome)
    } else {
        right
    };

    // Icône, nom, badge.
    let icon_rect = Rect::from_min_size(header.min, Vec2::splat(26.0));
    paint_quest_icon(ui, &painter, &design, deps, current.entry, icon_rect);
    let badge_text = format!("{}/{}", current.done, current.total);
    let badge_font = design::text::label_strong_font(ui.ctx(), 13.0);
    let badge_galley = ui.fonts_mut(|f| {
        f.layout_no_wrap(
            badge_text,
            badge_font,
            if all_done { GREEN_TEXT } else { NAME },
        )
    });
    // Sans liste à ouvrir, le badge n'a pas de chevron.
    let badge_width = if multi {
        9.0 + badge_galley.size().x + 6.0 + 10.0 + 7.0
    } else {
        9.0 + badge_galley.size().x + 9.0
    };
    let dot_width = if view.pending.is_some() && view.pending_deferred {
        9.0 + GAP
    } else {
        0.0
    };
    let name_left = icon_rect.right() + GAP;
    let name_max = (name_limit - 16.0 - dot_width - badge_width - GAP - name_left).max(20.0);
    let name = current
        .entry
        .map(|e| e.name.as_str())
        .unwrap_or("Quête inconnue");
    let name_font = design::text::label_strong_font(ui.ctx(), 14.0);
    let name_galley = ui.fonts_mut(|f| {
        let mut job = egui::text::LayoutJob::single_section(
            name.to_string(),
            egui::TextFormat::simple(name_font, if all_done { GREEN_TEXT } else { NAME }),
        );
        job.wrap.max_width = name_max;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        f.layout_job(job)
    });
    let name_rect = Rect::from_min_size(
        Pos2::new(name_left, header.center().y - name_galley.size().y / 2.0),
        name_galley.size(),
    );
    painter.galley(name_rect.min, name_galley, NAME);
    ui.interact(name_rect, ui.id().with("quest-name"), Sense::hover())
        .on_hover_text(name);
    let badge = Rect::from_min_size(
        Pos2::new(name_rect.right() + GAP, header.center().y - 12.0),
        Vec2::new(badge_width, 24.0),
    );
    let badge_tip = if multi {
        format!(
            "Réussie par {} personnage(s) sur {} — voir les quêtes suivies",
            current.done, current.total
        )
    } else {
        format!(
            "Réussie par {} personnage(s) sur {}",
            current.done, current.total
        )
    };
    let badge_response = ui
        .interact(
            badge,
            ui.id().with("quest-badge"),
            if multi {
                Sense::click()
            } else {
                Sense::hover()
            },
        )
        .on_hover_text(badge_tip);
    let (fill, border) = if all_done {
        (GREEN_BG, GREEN_BORDER)
    } else {
        (BADGE_BG, BADGE_BORDER)
    };
    painter.rect(
        badge,
        CornerRadius::same(12),
        fill,
        Stroke::new(
            1.0,
            if multi && (menu_open || badge_response.hovered()) {
                GOLD_RING
            } else {
                border
            },
        ),
        egui::StrokeKind::Inside,
    );
    let text_pos = Pos2::new(
        badge.left() + 9.0,
        badge.center().y - badge_galley.size().y / 2.0,
    );
    let text_width = badge_galley.size().x;
    painter.galley(text_pos, badge_galley, NAME);
    if multi {
        let chevron = Rect::from_center_size(
            Pos2::new(text_pos.x + text_width + 6.0 + 5.0, badge.center().y),
            Vec2::new(10.0, 6.0),
        );
        paint_chevron(&painter, &design, chevron, menu_open, false);
        if badge_response.clicked() {
            menu_open = !menu_open;
        }
    }
    if view.pending.is_some() && view.pending_deferred {
        let dot = Rect::from_center_size(
            Pos2::new(badge.right() + GAP + 4.5, header.center().y),
            Vec2::splat(9.0),
        );
        painter.circle_filled(dot.center(), 4.5, AMBER);
        let response = ui
            .interact(dot.expand(3.0), ui.id().with("quest-dot"), Sense::click())
            .on_hover_text("Réussite à attribuer — cliquer pour choisir");
        if response.clicked() {
            outcome.actions.push(QuestAction::ReopenPending);
        }
    }

    let mut y = header.bottom() + GAP;

    // Liste des quêtes suivies.
    if menu_open {
        let list = Rect::from_min_size(
            Pos2::new(inner_left, y),
            Vec2::new(
                inner_right - inner_left,
                8.0 + MENU_ROW_H * view.quests.len() as f32,
            ),
        );
        painter.rect(
            list,
            CornerRadius::same(6),
            MENU_BG,
            Stroke::new(1.0, GOLD_RING),
            egui::StrokeKind::Inside,
        );
        for (index, quest) in view.quests.iter().enumerate() {
            let row = Rect::from_min_size(
                Pos2::new(
                    list.left() + 4.0,
                    list.top() + 4.0 + MENU_ROW_H * index as f32,
                ),
                Vec2::new(list.width() - 8.0, MENU_ROW_H),
            );
            let response =
                ui.interact(row, ui.id().with(("quest-menu-row", index)), Sense::click());
            if index == view.current || response.hovered() {
                painter.rect_filled(row, CornerRadius::same(4), MENU_SELECTED);
            }
            let icon = Rect::from_min_size(
                Pos2::new(row.left() + 6.0, row.center().y - 11.0),
                Vec2::splat(22.0),
            );
            paint_quest_icon(ui, &painter, &design, deps, quest.entry, icon);
            let complete = quest.total > 0 && quest.done >= quest.total;
            let count = format!("{}/{}", quest.done, quest.total);
            let color = if complete { GREEN_TEXT } else { MUTED };
            let count_font = design::text::label_font(ui.ctx(), 12.0);
            let count_galley = ui.fonts_mut(|f| f.layout_no_wrap(count, count_font, color));
            painter.galley(
                Pos2::new(
                    row.right() - 6.0 - count_galley.size().x,
                    row.center().y - count_galley.size().y / 2.0,
                ),
                count_galley.clone(),
                color,
            );
            // Coche peinte : la police du jeu n'a pas le glyphe « ✓ ».
            let tick_space = if complete {
                let tick = Rect::from_center_size(
                    Pos2::new(
                        row.right() - 6.0 - count_galley.size().x - 9.0,
                        row.center().y,
                    ),
                    Vec2::splat(12.0),
                );
                design.paint_icon(&painter, tick, DsIcon::Tick, GREEN_TEXT);
                18.0
            } else {
                0.0
            };
            let name = quest
                .entry
                .map(|e| e.name.as_str())
                .unwrap_or("Quête inconnue");
            let max =
                row.right() - 6.0 - count_galley.size().x - tick_space - GAP - (icon.right() + GAP);
            let row_font = design::text::label_font(ui.ctx(), 13.0);
            let galley = ui.fonts_mut(|f| {
                let mut job = egui::text::LayoutJob::single_section(
                    name.to_string(),
                    egui::TextFormat::simple(row_font, if complete { GREEN_TEXT } else { TEXT }),
                );
                job.wrap.max_width = max.max(20.0);
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                f.layout_job(job)
            });
            painter.galley(
                Pos2::new(icon.right() + GAP, row.center().y - galley.size().y / 2.0),
                galley,
                TEXT,
            );
            if response.clicked() {
                outcome.actions.push(QuestAction::Select(index));
                menu_open = false;
            }
        }
        y = list.bottom() + GAP;
    }
    ui.data_mut(|d| d.insert_temp(menu_id, menu_open));

    if chrome.compact {
        return outcome;
    }

    // Ligne du bas.
    let row = Rect::from_min_max(
        Pos2::new(inner_left, y),
        Pos2::new(inner_right, block.bottom() - PAD_Y),
    );
    if let (true, Some(pending), Some(layout)) = (asking, view.pending, choice_layout.as_ref()) {
        show_choice(
            ui,
            &painter,
            &design,
            deps,
            row,
            pending,
            layout,
            choice_id,
            &mut outcome,
        );
        return outcome;
    }
    let collapse = Rect::from_center_size(
        Pos2::new(row.right() - 12.0, row.top() + PORTRAIT / 2.0),
        Vec2::splat(24.0),
    );
    let response = ui
        .interact(collapse, ui.id().with("quest-collapse"), Sense::click())
        .on_hover_text("Mode compact");
    paint_chevron(&painter, &design, collapse, true, response.hovered());
    if response.clicked() {
        outcome.actions.push(QuestAction::SetCompact(true));
    }
    let center_y = row.top() + PORTRAIT / 2.0;
    if all_done {
        let font = design::text::label_font(ui.ctx(), 13.0);
        let galley = ui.fonts_mut(|f| {
            f.layout_no_wrap(
                "Tous les personnages ont réussi la quête.".to_string(),
                font,
                GREEN_TEXT,
            )
        });
        design.paint_icon(
            &painter,
            Rect::from_center_size(Pos2::new(row.left() + 7.0, center_y), Vec2::splat(14.0)),
            DsIcon::Tick,
            GREEN_TEXT,
        );
        painter.galley(
            Pos2::new(row.left() + 20.0, center_y - galley.size().y / 2.0),
            galley,
            GREEN_TEXT,
        );
        return outcome;
    }
    let todo: Vec<&QuestCharacter> = view.characters.iter().filter(|c| !c.validated).collect();
    let done: Vec<&QuestCharacter> = view.characters.iter().filter(|c| c.validated).collect();
    let shown = todo.len().min(MAX_PORTRAITS);
    let hidden = todo.len() - shown;
    for (index, character) in todo.iter().take(shown).enumerate() {
        let rect = Rect::from_min_size(
            Pos2::new(
                row.left() + index as f32 * (PORTRAIT + PORTRAIT_GAP),
                row.top(),
            ),
            Vec2::splat(PORTRAIT),
        );
        let response = ui
            .interact(
                rect,
                ui.id().with(("quest-portrait", &character.name)),
                Sense::click(),
            )
            .on_hover_text(format!(
                "{} — cliquer pour valider à la main",
                character.name
            ));
        paint_portrait(
            ui,
            &painter,
            deps.portraits,
            rect,
            character,
            response.hovered(),
        );
        if response.clicked() {
            outcome
                .actions
                .push(QuestAction::Validate(character.name.clone()));
        }
    }
    // Badges, de droite à gauche : réussis puis « à faire » cachés.
    let mut badge_right = collapse.left() - 6.0;
    if !done.is_empty() {
        let names: Vec<&str> = done.iter().map(|c| c.name.as_str()).collect();
        let rect = count_badge(
            ui,
            &painter,
            &design,
            badge_right,
            center_y,
            done.len(),
            DsIcon::Tick,
            (GREEN_BG, GREEN_BORDER, GREEN_TEXT),
        );
        ui.interact(rect, ui.id().with("quest-done"), Sense::hover())
            .on_hover_text(format!("Réussie par : {}", names.join(", ")));
        badge_right = rect.left() - 6.0;
    }
    if hidden > 0 {
        let names: Vec<&str> = todo.iter().skip(shown).map(|c| c.name.as_str()).collect();
        let rect = count_badge(
            ui,
            &painter,
            &design,
            badge_right,
            center_y,
            hidden,
            DsIcon::Clock,
            (GOLD_BG, GOLD_BORDER, GOLD_TEXT),
        );
        ui.interact(rect, ui.id().with("quest-hidden"), Sense::hover())
            .on_hover_text(format!("Encore à faire : {}", names.join(", ")));
    }
    outcome
}

fn tab(ui: &Ui, design: &DesignSystem, rect: Rect, icon: DsIcon, tip: &str, id: &str) -> bool {
    let response = ui
        .interact(rect, ui.id().with(id), Sense::click())
        .on_hover_text(tip);
    ui.painter().rect_filled(
        rect,
        CornerRadius {
            nw: 4,
            ne: 4,
            sw: 0,
            se: 0,
        },
        TAB_BG,
    );
    let size = design::components::icon_button::glyph_fit(design.icon_native_size(icon), 14.0);
    design.paint_icon(
        ui.painter(),
        Rect::from_center_size(rect.center(), size),
        icon,
        if response.hovered() {
            design::tokens::ICON_TINT_HOVER
        } else {
            design::tokens::ICON_TINT
        },
    );
    response.clicked()
}

fn nav_button(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    left: bool,
    tip: &str,
    id: &str,
) -> bool {
    let response = ui
        .interact(rect, ui.id().with(id), Sense::click())
        .on_hover_text(tip);
    painter.rect(
        rect,
        CornerRadius::same(4),
        if response.hovered() {
            NAV_BORDER
        } else {
            NAV_BG
        },
        Stroke::new(1.0, NAV_BORDER),
        egui::StrokeKind::Inside,
    );
    let c = rect.center();
    let points = if left {
        vec![
            Pos2::new(c.x + 2.0, c.y - 4.0),
            Pos2::new(c.x - 2.0, c.y),
            Pos2::new(c.x + 2.0, c.y + 4.0),
        ]
    } else {
        vec![
            Pos2::new(c.x - 2.0, c.y - 4.0),
            Pos2::new(c.x + 2.0, c.y),
            Pos2::new(c.x - 2.0, c.y + 4.0),
        ]
    };
    painter.add(egui::Shape::line(
        points,
        Stroke::new(1.8, Color32::from_rgb(0xe6, 0xf2, 0xf2)),
    ));
    response.clicked()
}

fn paint_chevron(
    painter: &egui::Painter,
    design: &DesignSystem,
    rect: Rect,
    up: bool,
    hovered: bool,
) {
    let size = Vec2::new(12.0, 7.0).min(rect.size());
    let glyph = Rect::from_center_size(rect.center(), size);
    let tint = if hovered {
        design::tokens::ICON_TINT_HOVER
    } else {
        Color32::WHITE
    };
    if up {
        let mut mesh = egui::Mesh::with_texture(design.icon(DsIcon::ChevronDown).id());
        mesh.add_rect_with_uv(
            glyph,
            Rect::from_min_max(Pos2::new(0.0, 1.0), Pos2::new(1.0, 0.0)),
            tint,
        );
        painter.add(egui::Shape::mesh(mesh));
    } else {
        design.paint_icon(painter, glyph, DsIcon::ChevronDown, tint);
    }
}

#[allow(clippy::too_many_arguments)]
fn count_badge(
    ui: &Ui,
    painter: &egui::Painter,
    design: &DesignSystem,
    right: f32,
    center_y: f32,
    count: usize,
    icon: DsIcon,
    (fill, border, text): (Color32, Color32, Color32),
) -> Rect {
    let font = design::text::label_strong_font(ui.ctx(), 13.0);
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(count.to_string(), font, text));
    let width = 9.0 + 12.0 + 5.0 + galley.size().x + 9.0;
    let rect = Rect::from_min_size(
        Pos2::new(right - width, center_y - 13.0),
        Vec2::new(width, 26.0),
    );
    painter.rect(
        rect,
        CornerRadius::same(13),
        fill,
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    let size = design::components::icon_button::glyph_fit(design.icon_native_size(icon), 12.0);
    design.paint_icon(
        painter,
        Rect::from_center_size(Pos2::new(rect.left() + 9.0 + 6.0, center_y), size),
        icon,
        text,
    );
    painter.galley(
        Pos2::new(
            rect.left() + 9.0 + 12.0 + 5.0,
            center_y - galley.size().y / 2.0,
        ),
        galley,
        text,
    );
    rect
}

fn paint_quest_icon(
    ui: &Ui,
    painter: &egui::Painter,
    design: &DesignSystem,
    deps: &mut QuestDeps<'_>,
    entry: Option<&QuestEntry>,
    rect: Rect,
) {
    let texture = entry.and_then(|e| e.icon.icon_ref()).and_then(|icon| {
        deps.remote_icon_textures.resolve_fit(
            ui.ctx(),
            deps.remote_icons,
            &icon,
            rect.size() * ui.ctx().pixels_per_point(),
        )
    });
    match texture {
        Some(texture) => {
            painter.image(
                texture.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => {
            let icon = if entry.is_some_and(|e| e.kind.is_exploit()) {
                DsIcon::Trophy
            } else {
                DsIcon::Book
            };
            let size = design::components::icon_button::glyph_fit(
                design.icon_native_size(icon),
                rect.width() * 0.8,
            );
            design.paint_icon(
                painter,
                Rect::from_center_size(rect.center(), size),
                icon,
                Color32::WHITE,
            );
        }
    }
}

fn paint_portrait(
    ui: &Ui,
    painter: &egui::Painter,
    portraits: &PortraitAtlas,
    rect: Rect,
    character: &QuestCharacter,
    hovered: bool,
) {
    painter.circle_filled(
        rect.center(),
        rect.width() / 2.0,
        Color32::from_rgb(0x12, 0x17, 0x1a),
    );
    let inner = rect.shrink(2.0);
    if let Some(texture) = portraits.texture_fit(
        ui.ctx(),
        &character.class_name,
        character.gender,
        false,
        inner.width() * ui.ctx().pixels_per_point(),
    ) {
        painter.image(
            texture.id(),
            inner,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    painter.circle_stroke(
        rect.center(),
        rect.width() / 2.0 - 1.0,
        Stroke::new(2.0, if hovered { GREEN_TEXT } else { GOLD_RING }),
    );
}

/// La mise en page du choix : les puces des candidats, réparties en lignes dans la largeur fixe.
struct ChoiceRows {
    chips: Vec<(String, f32)>,
    rows: Vec<Vec<usize>>,
    height: f32,
}

fn choice_rows(ui: &Ui, pending: &PendingSuccess) -> ChoiceRows {
    let font = design::text::label_font(ui.ctx(), 12.5);
    let available = WIDTH - 2.0 * PAD_X;
    let buttons = 2.0 * 86.0 + GAP;
    let chips: Vec<(String, f32)> = pending
        .candidates
        .iter()
        .map(|name| {
            let width = ui
                .fonts_mut(|f| f.layout_no_wrap(name.clone(), font.clone(), TEXT))
                .size()
                .x;
            (name.clone(), 3.0 + 26.0 + 6.0 + width.min(140.0) + 10.0)
        })
        .collect();
    let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
    let mut x = 0.0;
    for (index, (_, width)) in chips.iter().enumerate() {
        // La dernière ligne garde la place des deux boutons.
        if x + width > available - buttons && !rows.last().is_some_and(Vec::is_empty) {
            rows.push(Vec::new());
            x = 0.0;
        }
        if let Some(row) = rows.last_mut() {
            row.push(index);
        }
        x += width + 6.0;
    }
    let height = rows.len() as f32 * CHIP_H + (rows.len() as f32 - 1.0).max(0.0) * 6.0;
    ChoiceRows {
        chips,
        rows,
        height,
    }
}

#[allow(clippy::too_many_arguments)]
fn show_choice(
    ui: &mut Ui,
    painter: &egui::Painter,
    design: &DesignSystem,
    deps: &mut QuestDeps<'_>,
    row: Rect,
    pending: &PendingSuccess,
    layout: &ChoiceRows,
    choice_id: egui::Id,
    outcome: &mut QuestOutcome,
) {
    let key = choice_id.with(pending.at);
    let mut picked: Vec<String> = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let question = format!(
        "Réussie ×{} : {} parmi ces personnages ?",
        pending.count,
        if pending.count > 1 {
            "lesquels"
        } else {
            "lequel"
        }
    );
    painter.text(
        Pos2::new(row.left(), row.top()),
        Align2::LEFT_TOP,
        question,
        design::text::label_font(ui.ctx(), 12.5),
        GOLD_TEXT,
    );
    let top = row.top() + 18.0 + 6.0;
    let font = design::text::label_font(ui.ctx(), 12.5);
    for (line, indexes) in layout.rows.iter().enumerate() {
        let mut x = row.left();
        let y = top + line as f32 * (CHIP_H + 6.0);
        for &index in indexes {
            let (name, width) = &layout.chips[index];
            let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(*width, CHIP_H));
            let on = picked.contains(name);
            let response = ui.interact(rect, choice_id.with(("chip", index)), Sense::click());
            painter.rect(
                rect,
                CornerRadius::same(16),
                if on {
                    GREEN_BG
                } else {
                    Color32::from_rgb(0x22, 0x26, 0x2a)
                },
                Stroke::new(
                    2.0,
                    if on {
                        Color32::from_rgb(0x3f, 0xbf, 0x5a)
                    } else if response.hovered() {
                        GOLD_RING
                    } else {
                        BADGE_BORDER
                    },
                ),
                egui::StrokeKind::Inside,
            );
            let portrait = Rect::from_min_size(
                Pos2::new(rect.left() + 3.0, rect.top() + 3.0),
                Vec2::splat(26.0),
            );
            if let Some(character) = deps_character(deps, name) {
                if let Some(texture) = deps.portraits.texture_fit(
                    ui.ctx(),
                    &character.0,
                    character.1,
                    false,
                    26.0 * ui.ctx().pixels_per_point(),
                ) {
                    painter.image(
                        texture.id(),
                        portrait,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            }
            let galley = ui.fonts_mut(|f| {
                let mut job = egui::text::LayoutJob::single_section(
                    name.clone(),
                    egui::TextFormat::simple(font.clone(), TEXT),
                );
                job.wrap.max_width = 140.0;
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                f.layout_job(job)
            });
            painter.galley(
                Pos2::new(
                    portrait.right() + 6.0,
                    rect.center().y - galley.size().y / 2.0,
                ),
                galley,
                TEXT,
            );
            if response.clicked() {
                if on {
                    picked.retain(|n| n != name);
                } else {
                    picked.push(name.clone());
                }
            }
            x += width + 6.0;
        }
    }
    // « Plus tard » et « Valider », au bout de la dernière ligne.
    let last_y = top + (layout.rows.len() as f32 - 1.0).max(0.0) * (CHIP_H + 6.0) + CHIP_H / 2.0;
    let ok = Rect::from_center_size(Pos2::new(row.right() - 43.0, last_y), Vec2::new(86.0, 28.0));
    let later = ok.translate(Vec2::new(-(86.0 + GAP), 0.0));
    let ready = picked.len() == pending.count as usize;
    let later_response = ui.interact(later, choice_id.with("later"), Sense::click());
    painter.rect(
        later,
        CornerRadius::same(5),
        Color32::from_rgb(0x2b, 0x2f, 0x33),
        Stroke::new(
            1.0,
            if later_response.hovered() {
                GOLD_RING
            } else {
                Color32::from_rgb(0x4a, 0x4f, 0x55)
            },
        ),
        egui::StrokeKind::Inside,
    );
    painter.text(
        later.center(),
        Align2::CENTER_CENTER,
        "Plus tard",
        design::text::label_font(ui.ctx(), 12.5),
        Color32::from_rgb(0xe9, 0xe2, 0xd0),
    );
    let ok_response = ui
        .interact(ok, choice_id.with("ok"), Sense::click())
        .on_hover_text(if ready {
            "Valider ces personnages"
        } else {
            "Choisir autant de personnages que de réussites"
        });
    painter.rect(
        ok,
        CornerRadius::same(5),
        if ready {
            Color32::from_rgb(0xe4, 0xce, 0x8e)
        } else {
            Color32::from_rgb(0x6f, 0x66, 0x50)
        },
        Stroke::new(1.0, Color32::from_rgb(0xb8, 0x9c, 0x5c)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        ok.center(),
        Align2::CENTER_CENTER,
        "Valider",
        design::text::label_strong_font(ui.ctx(), 12.5),
        Color32::from_rgb(0x2b, 0x25, 0x19),
    );
    let _ = design;
    if later_response.clicked() {
        outcome.actions.push(QuestAction::DeferPending);
    }
    if ok_response.clicked() && ready {
        outcome
            .actions
            .push(QuestAction::ResolvePending(std::mem::take(&mut picked)));
    }
    ui.data_mut(|d| d.insert_temp(key, picked));
}

/// La classe et le sexe d'un candidat — lus dans le cache que l'hôte remplit avec la vue.
fn deps_character(_deps: &QuestDeps<'_>, name: &str) -> Option<(String, Gender)> {
    CANDIDATES.with(|cell| cell.borrow().get(name).cloned())
}

thread_local! {
    static CANDIDATES: std::cell::RefCell<std::collections::HashMap<String, (String, Gender)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Fait connaître au panneau la classe des candidats d'un choix (ils ne sont pas forcément dans
/// `QuestView::characters` : un personnage d'un autre compte peut avoir joué).
pub fn set_candidate_classes(classes: impl IntoIterator<Item = (String, String, Gender)>) {
    CANDIDATES.with(|cell| {
        let mut map = cell.borrow_mut();
        map.clear();
        for (name, class_name, gender) in classes {
            map.insert(name, (class_name, gender));
        }
    });
}

/// La pagination « ‹ n/N › » posée à gauche de `right` ; rend la gauche de la place occupée.
fn pagination(
    ui: &mut Ui,
    painter: &egui::Painter,
    view: &QuestView<'_>,
    header: Rect,
    right: f32,
    outcome: &mut QuestOutcome,
) -> f32 {
    let next = Rect::from_center_size(
        Pos2::new(right - 12.0, header.center().y),
        Vec2::splat(24.0),
    );
    let page_text = format!("{}/{}", view.current + 1, view.quests.len());
    let page_font = design::text::label_strong_font(ui.ctx(), 13.0);
    let page_width = ui
        .fonts_mut(|f| f.layout_no_wrap(page_text.clone(), page_font.clone(), TEXT))
        .size()
        .x
        .max(26.0);
    let page = Rect::from_center_size(
        Pos2::new(next.left() - 6.0 - page_width / 2.0, header.center().y),
        Vec2::new(page_width, 20.0),
    );
    let prev = Rect::from_center_size(
        Pos2::new(page.left() - 6.0 - 12.0, header.center().y),
        Vec2::splat(24.0),
    );
    if nav_button(ui, painter, prev, true, "Quête précédente", "quest-prev") {
        outcome.actions.push(QuestAction::Step(-1));
    }
    if nav_button(ui, painter, next, false, "Quête suivante", "quest-next") {
        outcome.actions.push(QuestAction::Step(1));
    }
    let galley = ui.fonts_mut(|f| {
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &(view.current + 1).to_string(),
            0.0,
            egui::TextFormat::simple(page_font.clone(), GOLD_TEXT),
        );
        job.append(
            &format!("/{}", view.quests.len()),
            0.0,
            egui::TextFormat::simple(page_font.clone(), TEXT),
        );
        f.layout_job(job)
    });
    painter.galley(page.center() - galley.size() / 2.0, galley, TEXT);
    prev.left()
}
