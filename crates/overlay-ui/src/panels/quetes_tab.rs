//! **Onglet « Suivi » des Options, mode « Quêtes »** (2026-11-30, maquette validée par
//! l'utilisateur) — chercher une quête ou un exploit, le suivre, voir où en sont les personnages
//! déclarés et choisir quand leurs validations s'effacent.
//!
//! Tout se passe sur un **brouillon** (`QuestTracking` cloné à l'ouverture de la fenêtre) : rien
//! n'est appliqué avant « Valider », comme le reste de la fenêtre. L'hôte reprend alors la liste
//! et les modes d'effacement, sans toucher aux validations des quêtes restées suivies
//! (`quest_host::QuestHost::apply_options`).
//!
//! **Tous les personnages déclarés** comptent ici, tous comptes confondus : l'avancement s'écrit
//! « n / 62 ». Le panneau en jeu, lui, ne montre que le compte en cours.

use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use overlay_engine::{QuestEntry, QuestIndex, QuestKind, QuestReset, QuestTracking};

use crate::design::{self, DesignSystem, DsIcon};
use crate::panels::notifications;
use crate::remote_icons::{RemoteIconStore, RemoteIconTextures};

/// Résultats affichés au plus — au-delà, il faut préciser la recherche.
const MAX_RESULTS: usize = 30;
const ROW_H: f32 = 44.0;
const ICON: f32 = 30.0;
const ROW_GAP: f32 = 4.0;
const GAP: f32 = 10.0;
const NAME_SIZE: f32 = 14.0;
const SMALL_SIZE: f32 = 12.0;

const ROW_BG: Color32 = Color32::from_rgb(0x1d, 0x20, 0x23);
const ROW_BG_FOLLOWED: Color32 = Color32::from_rgb(0x1e, 0x26, 0x20);
const ROW_BORDER: Color32 = Color32::from_rgb(0x2f, 0x34, 0x39);
const ROW_BORDER_OPEN: Color32 = Color32::from_rgb(0xc9, 0xa9, 0x5c);
const ROW_BG_OPEN: Color32 = Color32::from_rgb(0x26, 0x29, 0x2a);
const NAME: Color32 = Color32::from_rgb(0xf1, 0xea, 0xd6);
const PATH: Color32 = Color32::from_rgb(0xa9, 0xae, 0xb2);
const GREEN_TEXT: Color32 = Color32::from_rgb(0x9f, 0xe0, 0xa9);
const GREEN_BG: Color32 = Color32::from_rgb(0x24, 0x39, 0x2a);
const GREEN_BORDER: Color32 = Color32::from_rgb(0x3f, 0x7a, 0x4a);
const FOLLOW_BG: Color32 = Color32::from_rgb(0xe8, 0xd5, 0xa0);
const FOLLOW_BORDER: Color32 = Color32::from_rgb(0xb8, 0x9c, 0x5c);
const FOLLOW_TEXT: Color32 = Color32::from_rgb(0x2b, 0x25, 0x19);
const BAR_BG: Color32 = Color32::from_rgb(0x2b, 0x2f, 0x33);
const BAR_FILL: Color32 = Color32::from_rgb(0xc9, 0xa9, 0x5c);
const BAR_DONE: Color32 = Color32::from_rgb(0x5f, 0xb8, 0x6c);

/// Quêtes ou exploits : la recherche ne mélange jamais les deux.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuestFilter {
    #[default]
    Quests,
    Exploits,
}

/// Ce que l'onglet garde entre deux frames.
#[derive(Debug, Default, Clone)]
pub struct QuetesTabState {
    pub search: String,
    pub filter: QuestFilter,
    /// La quête suivie dépliée (mode d'effacement), s'il y en a une.
    pub expanded: Option<i64>,
}

/// Ce que l'onglet reçoit de la fenêtre.
pub struct QuetesContext<'a> {
    /// Le brouillon, modifié en place.
    pub draft: &'a mut QuestTracking,
    /// Tous les personnages déclarés, tous comptes confondus.
    pub characters: &'a [String],
    pub index: &'a QuestIndex,
    pub remote_icons: &'a RemoteIconStore,
    pub remote_icon_textures: &'a mut RemoteIconTextures,
}

/// Le mode d'effacement proposé à l'ajout : une quête répétable se refait chaque jour.
pub fn default_reset(kind: QuestKind) -> QuestReset {
    if kind == QuestKind::Repeatable {
        QuestReset::Daily
    } else {
        QuestReset::Never
    }
}

/// Peint le mode « Quêtes » sous l'interrupteur du Suivi.
pub fn show(
    ui: &mut egui::Ui,
    width: f32,
    state: &mut QuetesTabState,
    ctx: &mut QuetesContext<'_>,
) {
    let design = DesignSystem::get(ui.ctx());
    intro(ui, width);
    ui.add_space(GAP);

    ui.add(
        design::input(&mut state.search)
            .placeholder("Rechercher une quête par nom ou zone")
            .leading_icon(DsIcon::Search)
            .clearable(true)
            .width(width)
            .log_name("options-quetes-recherche"),
    );
    ui.add_space(GAP * 0.6);
    let exploits = state.filter == QuestFilter::Exploits;
    let results = ctx.index.search(&state.search, exploits, usize::MAX);
    ui.allocate_ui_with_layout(
        Vec2::new(width, 30.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.add(
                design::switch(&mut state.filter)
                    .slot(QuestFilter::Quests, "Quêtes")
                    .icon_beside_label(DsIcon::Book)
                    .slot(QuestFilter::Exploits, "Exploits")
                    .icon_beside_label(DsIcon::Trophy)
                    .width(220.0)
                    .log_name("options-quetes-filtre"),
            );
            if state.search.chars().count() >= 2 {
                ui.add_space(GAP);
                let count = results.len();
                let text = match count {
                    0 => "Aucun résultat".to_string(),
                    1 => "1 résultat".to_string(),
                    n => format!("{n} résultats"),
                };
                ui.label(
                    RichText::new(text)
                        .color(notifications::SUBDUED)
                        .size(SMALL_SIZE + 1.0),
                );
            }
        },
    );
    if !results.is_empty() {
        ui.add_space(GAP * 0.6);
        for entry in results.iter().take(MAX_RESULTS) {
            result_row(ui, &design, width, entry, ctx);
            ui.add_space(ROW_GAP);
        }
        if results.len() > MAX_RESULTS {
            ui.label(
                RichText::new(format!(
                    "… {} autres : précisez la recherche.",
                    results.len() - MAX_RESULTS
                ))
                .color(notifications::SUBDUED)
                .size(SMALL_SIZE),
            );
        }
    }

    ui.add_space(GAP * 1.6);
    ui.add(design::heading("Quêtes suivies"));
    ui.add_space(GAP * 0.6);
    if ctx.draft.quests.is_empty() {
        ui.label(
            RichText::new("Aucune quête suivie : cherchez-en une ci-dessus.")
                .color(notifications::SUBDUED)
                .size(notifications::BODY_FONT_SIZE),
        );
        return;
    }
    let ids: Vec<i64> = ctx.draft.quests.iter().map(|q| q.id).collect();
    let mut remove = None;
    for id in ids {
        if followed_row(ui, &design, width, id, state, ctx) {
            remove = Some(id);
        }
        ui.add_space(ROW_GAP);
    }
    if let Some(id) = remove {
        ctx.draft.untrack(id);
        if state.expanded == Some(id) {
            state.expanded = None;
        }
        tracing::info!(quest = id, "[options] quête retirée du suivi");
    }
}

/// Le paragraphe d'explication, avec ses deux passages en gras.
fn intro(ui: &mut egui::Ui, width: f32) {
    let regular = design::text::label_font(ui.ctx(), notifications::BODY_FONT_SIZE);
    let strong = design::text::label_strong_font(ui.ctx(), notifications::BODY_FONT_SIZE);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    let mut push = |text: &str, font: &egui::FontId, color: Color32| {
        job.append(
            text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                ..Default::default()
            },
        );
    };
    let text = notifications::SUBDUED;
    push("Chaque quête suivie l'est pour ", &regular, text);
    push("tous les personnages déclarés", &strong, NAME);
    push(
        " dans l'onglet Personnages, tous comptes confondus. Par-dessus le jeu, l'overlay n'affiche \
         que ceux du ",
        &regular,
        text,
    );
    push("compte en cours", &strong, NAME);
    push(", reconnu par la fenêtre du jeu.", &regular, text);
    ui.label(job);
}

/// Une ligne de résultat : icône, nom et chemin, type, bouton « Suivre ».
fn result_row(
    ui: &mut egui::Ui,
    design: &DesignSystem,
    width: f32,
    entry: &QuestEntry,
    ctx: &mut QuetesContext<'_>,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, ROW_H), Sense::hover());
    let followed = ctx.draft.is_tracked(entry.id);
    let painter = ui.painter().clone();
    painter.rect(
        rect,
        CornerRadius::same(4),
        if followed { ROW_BG_FOLLOWED } else { ROW_BG },
        Stroke::new(1.0, ROW_BORDER),
        egui::StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 8.0 + ICON / 2.0, rect.center().y),
        Vec2::splat(ICON),
    );
    paint_icon(ui, &painter, design, ctx, Some(entry), icon_rect);

    // Le bouton, à droite.
    let button_w = 92.0;
    let button = Rect::from_center_size(
        Pos2::new(rect.right() - 8.0 - button_w / 2.0, rect.center().y),
        Vec2::new(button_w, 28.0),
    );
    let response = ui
        .interact(
            button,
            ui.id().with(("quest-follow", entry.id)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let (bg, border, color, label) = if followed {
        (GREEN_BG, GREEN_BORDER, GREEN_TEXT, "Suivie")
    } else {
        (FOLLOW_BG, FOLLOW_BORDER, FOLLOW_TEXT, "Suivre")
    };
    painter.rect(
        button,
        CornerRadius::same(4),
        if response.hovered() {
            bg.gamma_multiply(1.1)
        } else {
            bg
        },
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    let label_rect = painter.text(
        button.center() + Vec2::new(if followed { 8.0 } else { 0.0 }, 0.0),
        egui::Align2::CENTER_CENTER,
        label,
        design::text::label_strong_font(ui.ctx(), SMALL_SIZE + 0.5),
        color,
    );
    // Coche peinte : la police du jeu n'a pas le glyphe « ✓ ».
    if followed {
        design.paint_icon(
            &painter,
            Rect::from_center_size(
                Pos2::new(label_rect.left() - 9.0, button.center().y),
                Vec2::splat(12.0),
            ),
            DsIcon::Tick,
            color,
        );
    }
    if response.clicked() {
        if followed {
            ctx.draft.untrack(entry.id);
            tracing::info!(quest = entry.id, "[options] quête retirée du suivi");
        } else {
            ctx.draft.track(entry.id, default_reset(entry.kind));
            tracing::info!(quest = entry.id, "[options] quête suivie");
        }
    }

    // La pastille de type, avant le bouton.
    let type_font = design::text::label_font(ui.ctx(), SMALL_SIZE);
    let type_galley = painter.layout_no_wrap(
        entry.kind.label().to_string(),
        type_font,
        kind_color(entry.kind),
    );
    let chip = Rect::from_center_size(
        Pos2::new(
            button.left() - GAP - (type_galley.size().x + 14.0) / 2.0,
            rect.center().y,
        ),
        Vec2::new(type_galley.size().x + 14.0, 20.0),
    );
    painter.rect(
        chip,
        CornerRadius::same(10),
        Color32::TRANSPARENT,
        Stroke::new(1.0, kind_color(entry.kind).gamma_multiply(0.6)),
        egui::StrokeKind::Inside,
    );
    painter.galley(chip.center() - type_galley.size() / 2.0, type_galley, NAME);

    // Nom et chemin, coupés avant la pastille.
    let text_left = icon_rect.right() + GAP;
    let text_width = (chip.left() - GAP - text_left).max(20.0);
    let name = truncated(
        &painter,
        &entry.name,
        design::text::label_strong_font(ui.ctx(), NAME_SIZE),
        NAME,
        text_width,
    );
    let path = truncated(
        &painter,
        &entry.path,
        design::text::label_font(ui.ctx(), SMALL_SIZE),
        PATH,
        text_width,
    );
    let top = rect.center().y - (name.size().y + path.size().y + 2.0) / 2.0;
    painter.galley(Pos2::new(text_left, top), name.clone(), NAME);
    painter.galley(Pos2::new(text_left, top + name.size().y + 2.0), path, PATH);
}

/// Une quête suivie : icône, nom, avancement, remise à zéro, retrait — et, dépliée, le mode
/// d'effacement. Rend `true` quand le joueur la retire.
fn followed_row(
    ui: &mut egui::Ui,
    design: &DesignSystem,
    width: f32,
    id: i64,
    state: &mut QuetesTabState,
    ctx: &mut QuetesContext<'_>,
) -> bool {
    let entry = ctx.index.get(id);
    let now = overlay_engine::log_time::now_ms();
    let (done, total) = match ctx.draft.find(id) {
        Some(quest) => {
            let since = ctx.draft.since(quest, now);
            (
                quest.validated_count(ctx.characters.iter().map(String::as_str), since),
                ctx.characters.len(),
            )
        }
        None => (0, ctx.characters.len()),
    };
    let open = state.expanded == Some(id);
    let complete = total > 0 && done >= total;
    let mut removed = false;

    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW_H), Sense::click());
    let painter = ui.painter().clone();
    painter.rect(
        rect,
        CornerRadius::same(4),
        if open { ROW_BG_OPEN } else { ROW_BG },
        Stroke::new(1.0, if open { ROW_BORDER_OPEN } else { ROW_BORDER }),
        egui::StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 8.0 + ICON / 2.0, rect.center().y),
        Vec2::splat(ICON),
    );
    paint_icon(ui, &painter, design, ctx, entry, icon_rect);

    // Les deux boutons, à droite : retrait, puis remise à zéro.
    let side = 28.0;
    let delete = Rect::from_center_size(
        Pos2::new(rect.right() - 8.0 - side / 2.0, rect.center().y),
        Vec2::splat(side),
    );
    let reset = delete.translate(Vec2::new(-(side + 6.0), 0.0));
    if ui
        .put(
            reset,
            design::icon_button(DsIcon::Undo)
                .size(side)
                .tooltip("Remettre à zéro : tous les personnages repassent « à faire »")
                .log_name("options-quetes-remise-a-zero"),
        )
        .clicked()
    {
        if let Some(quest) = ctx.draft.find_mut(id) {
            quest.clear();
        }
        tracing::info!(quest = id, "[options] validations remises à zéro");
    }
    if ui
        .put(
            delete,
            design::icon_button(DsIcon::Delete)
                .size(side)
                .danger(true)
                .tooltip("Ne plus suivre cette quête")
                .log_name("options-quetes-retrait"),
        )
        .clicked()
    {
        removed = true;
    }

    // L'avancement : « n / N » et sa barre.
    let bar_w = 120.0;
    let bar = Rect::from_min_size(
        Pos2::new(reset.left() - GAP - bar_w, rect.center().y + 3.0),
        Vec2::new(bar_w, 5.0),
    );
    painter.rect_filled(bar, CornerRadius::same(2), BAR_BG);
    if total > 0 && done > 0 {
        let fill = Rect::from_min_size(
            bar.min,
            Vec2::new(bar_w * (done as f32 / total as f32).min(1.0), bar.height()),
        );
        painter.rect_filled(
            fill,
            CornerRadius::same(2),
            if complete { BAR_DONE } else { BAR_FILL },
        );
    }
    painter.text(
        Pos2::new(bar.right(), bar.top() - 3.0),
        egui::Align2::RIGHT_BOTTOM,
        format!("{done} / {total}"),
        design::text::label_font(ui.ctx(), SMALL_SIZE),
        if complete { GREEN_TEXT } else { PATH },
    );

    // Le nom, vert quand tout le monde a validé.
    let text_left = icon_rect.right() + GAP;
    let text_width = (bar.left() - GAP - text_left).max(20.0);
    let label = entry
        .map(|e| e.name.clone())
        .unwrap_or_else(|| format!("Quête n° {id}"));
    let color = if complete { GREEN_TEXT } else { NAME };
    let name = truncated(
        &painter,
        &label,
        design::text::label_strong_font(ui.ctx(), NAME_SIZE),
        color,
        text_width,
    );
    painter.galley(
        Pos2::new(text_left, rect.center().y - name.size().y / 2.0),
        name,
        color,
    );

    if response.clicked() && !removed {
        state.expanded = if open { None } else { Some(id) };
    }
    if open {
        expanded(ui, width, id, ctx);
    }
    removed
}

/// La ligne dépliée : le mode d'effacement et son explication.
fn expanded(ui: &mut egui::Ui, width: f32, id: i64, ctx: &mut QuetesContext<'_>) {
    let Some(quest) = ctx.draft.find_mut(id) else {
        return;
    };
    ui.add_space(ROW_GAP);
    // Le libellé et la liste centrés sur la hauteur de la liste — sinon la liste, plus haute que
    // la ligne de texte, déborde vers le bas (même mise en page que le canal du Chat).
    let row = ui
        .allocate_space(egui::vec2(width, design::tokens::SELECT_HEIGHT))
        .1;
    let mut cell = ui.new_child(egui::UiBuilder::new().max_rect(row));
    cell.horizontal_centered(|ui| {
        ui.add_space(ICON + 18.0);
        ui.label(
            RichText::new("Les validations s'effacent")
                .color(NAME)
                .size(notifications::BODY_FONT_SIZE),
        );
        ui.add_space(8.0);
        let mut select = design::select(&mut quest.reset);
        for reset in QuestReset::ALL {
            select = select.option(reset, reset.label());
        }
        select
            .width(170.0)
            .log_name("options-quetes-effacement")
            .show(ui);
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(ICON + 18.0);
        let hour = ctx.draft.day_start_hour;
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "Une quête répétable se refait : au nouveau jour ({hour:02}:00, heure réglée \
                     dans Paramètres › Suivi), tous les personnages repassent « à faire ». Une \
                     quête unique est réglée sur « Jamais ». Le Récap garde chaque réussite, quoi \
                     qu'il arrive aux validations."
                ))
                .color(PATH)
                .size(SMALL_SIZE + 0.5),
            )
            .wrap_mode(egui::TextWrapMode::Wrap),
        );
        let _ = width;
    });
    ui.add_space(ROW_GAP * 2.0);
}

fn kind_color(kind: QuestKind) -> Color32 {
    match kind {
        QuestKind::Main => Color32::from_rgb(0xe9, 0xc4, 0x6f),
        QuestKind::Secondary => Color32::from_rgb(0x9f, 0xc5, 0xe8),
        QuestKind::Repeatable => Color32::from_rgb(0x9f, 0xe0, 0xa9),
        QuestKind::Event => Color32::from_rgb(0xe8, 0x9f, 0xd0),
        QuestKind::Epic => Color32::from_rgb(0xd0, 0x9f, 0xff),
        QuestKind::Exploit => Color32::from_rgb(0xf0, 0xd2, 0x7a),
    }
}

/// Un texte coupé d'une ellipse s'il dépasse `width`.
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

fn paint_icon(
    ui: &egui::Ui,
    painter: &egui::Painter,
    design: &DesignSystem,
    ctx: &mut QuetesContext<'_>,
    entry: Option<&QuestEntry>,
    rect: Rect,
) {
    let texture = entry.and_then(|e| e.icon.icon_ref()).and_then(|icon| {
        ctx.remote_icon_textures.resolve_fit(
            ui.ctx(),
            ctx.remote_icons,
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
