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

/// Catégories de l'autocomplétion : quêtes, puis exploits.
const QUEST_FILTER: u16 = 1;
const EXPLOIT_FILTER: u16 = 2;
/// Une recherche par zone (« frigost ») commence à deux lettres, comme `QuestIndex::search`.
const MIN_QUERY_LEN: usize = 2;
const ROW_H: f32 = 44.0;
const ICON: f32 = 30.0;
const ROW_GAP: f32 = 4.0;
const GAP: f32 = 10.0;
const NAME_SIZE: f32 = 14.0;
const SMALL_SIZE: f32 = 12.0;

const ROW_BG: Color32 = Color32::from_rgb(0x1d, 0x20, 0x23);
const ROW_BORDER: Color32 = Color32::from_rgb(0x2f, 0x34, 0x39);
const ROW_BORDER_OPEN: Color32 = Color32::from_rgb(0xc9, 0xa9, 0x5c);
const ROW_BG_OPEN: Color32 = Color32::from_rgb(0x26, 0x29, 0x2a);
const NAME: Color32 = Color32::from_rgb(0xf1, 0xea, 0xd6);
const PATH: Color32 = Color32::from_rgb(0xa9, 0xae, 0xb2);
const GREEN_TEXT: Color32 = Color32::from_rgb(0x9f, 0xe0, 0xa9);
const BAR_BG: Color32 = Color32::from_rgb(0x2b, 0x2f, 0x33);
const BAR_FILL: Color32 = Color32::from_rgb(0xc9, 0xa9, 0x5c);
const BAR_DONE: Color32 = Color32::from_rgb(0x5f, 0xb8, 0x6c);
/// Le code couleur quêtes / exploits (2026-11-30, demande de l'utilisateur) : bleu pâle pour une
/// quête, orange doré pour un exploit — sur l'icône et le nom, dans l'autocomplétion (suggestions
/// et filtres) comme dans la liste des suivis. Propre à cet onglet : ni le Récap ni le panneau en
/// jeu ne le reprennent.
const QUEST_TINT: Color32 = Color32::from_rgb(0x9c, 0xc8, 0xf0);
const EXPLOIT_TINT: Color32 = Color32::from_rgb(0xf0, 0xa8, 0x30);
/// Les mêmes, foncées, pour la rangée surlignée de l'autocomplétion (2026-11-30) : sur son beige
/// (`#A58E63`), le bleu pâle tombait à 1,8:1 de contraste, illisible. Bleu nuit 4,4:1, brun
/// foncé 4,2:1 — mesurés WCAG.
const QUEST_TINT_ON_HIGHLIGHT: Color32 = Color32::from_rgb(0x12, 0x2c, 0x58);
const EXPLOIT_TINT_ON_HIGHLIGHT: Color32 = Color32::from_rgb(0x4a, 0x28, 0x00);

/// La teinte d'une quête sur la rangée surlignée — voir [`QUEST_TINT_ON_HIGHLIGHT`].
fn kind_tint_highlight(exploit: bool) -> Color32 {
    if exploit {
        EXPLOIT_TINT_ON_HIGHLIGHT
    } else {
        QUEST_TINT_ON_HIGHLIGHT
    }
}

/// La teinte d'une quête suivant sa nature — voir [`QUEST_TINT`].
fn kind_tint(exploit: bool) -> Color32 {
    if exploit {
        EXPLOIT_TINT
    } else {
        QUEST_TINT
    }
}

/// Ce que l'onglet garde entre deux frames.
#[derive(Debug, Default, Clone)]
pub struct QuetesTabState {
    pub search: String,
    /// Force l'ouverture des suggestions — **réservé aux planches** : hors écran, aucun champ n'a
    /// le focus.
    pub preview_open: bool,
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
    ui.add_space(INTRO_GAP);

    add_field(ui, width, state, ctx);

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
    intro_paragraph(
        ui,
        width,
        &[
            ("Chaque quête suivie l'est pour ", false),
            ("tous les personnages déclarés", true),
            (
                " dans l'onglet Personnages, tous comptes confondus. Par-dessus le jeu, l'overlay n'affiche que ceux du ",
                false,
            ),
            ("compte en cours", true),
            (", reconnu par la fenêtre du jeu.", false),
        ],
    );
}

/// Le paragraphe d'explication sous l'interrupteur Objets et monstres / Quêtes : texte atténué,
/// passages `true` en gras clair. Partagé avec le mode « Objets et monstres » (`suivi_tab`) pour
/// que les deux modes s'expliquent au même endroit, dans le même style.
pub(super) fn intro_paragraph(ui: &mut egui::Ui, width: f32, parts: &[(&str, bool)]) {
    let regular = design::text::label_font(ui.ctx(), notifications::BODY_FONT_SIZE);
    let strong = design::text::label_strong_font(ui.ctx(), notifications::BODY_FONT_SIZE);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    for &(text, bold) in parts {
        let (font, color) = if bold {
            (&strong, NAME)
        } else {
            (&regular, notifications::SUBDUED)
        };
        job.append(
            text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                ..Default::default()
            },
        );
    }
    ui.label(job);
}

/// L'écart entre le paragraphe d'explication et ce qui le suit.
pub(super) const INTRO_GAP: f32 = GAP;

/// Le champ d'ajout (2026-11-30, demande de l'utilisateur) : la même autocomplétion que les objets
/// et monstres — cinq suggestions visibles, puis la liste défile — avec une bande de filtres
/// Quêtes / Exploits. Chaque suggestion montre son type et son chemin à droite ; une quête déjà
/// suivie est grisée.
fn add_field(
    ui: &mut egui::Ui,
    width: f32,
    state: &mut QuetesTabState,
    ctx: &mut QuetesContext<'_>,
) {
    let quests = ctx.index.search(&state.search, false, usize::MAX);
    let exploits = ctx.index.search(&state.search, true, usize::MAX);
    let design = DesignSystem::get(ui.ctx());
    let glyph = |icon: DsIcon| Some(egui::load::SizedTexture::from_handle(design.icon(icon)));
    let all = ctx
        .remote_icon_textures
        .resolve(
            ui.ctx(),
            ctx.remote_icons,
            &overlay_engine::IconRef::for_all_categories(),
        )
        .map(|handle| egui::load::SizedTexture::from_handle(&handle));
    // Rien que les catégories présentes : la bande se calcule sur la liste non filtrée.
    let mut filters = vec![design::AutocompleteFilter::all("Tout", all)];
    if !quests.is_empty() {
        filters.push(
            design::AutocompleteFilter::category(
                QUEST_FILTER,
                "Quêtes",
                glyph(DsIcon::BookOutlined),
            )
            .tinted(QUEST_TINT, QUEST_TINT_ON_HIGHLIGHT),
        );
    }
    if !exploits.is_empty() {
        filters.push(
            design::AutocompleteFilter::category(
                EXPLOIT_FILTER,
                "Exploits",
                glyph(DsIcon::TrophyOutlined),
            )
            .tinted(EXPLOIT_TINT, EXPLOIT_TINT_ON_HIGHLIGHT),
        );
    }
    let found: Vec<&QuestEntry> = quests.iter().chain(&exploits).copied().collect();
    let entries: Vec<design::AutocompleteEntry> = found
        .iter()
        .map(|quest| {
            let category = if quest.kind.is_exploit() {
                EXPLOIT_FILTER
            } else {
                QUEST_FILTER
            };
            let mut entry = design::AutocompleteEntry::new(quest.name.clone(), category);
            entry.image = quest.icon.icon_ref().and_then(|icon| {
                ctx.remote_icon_textures
                    .resolve(ui.ctx(), ctx.remote_icons, &icon)
                    .map(|handle| egui::load::SizedTexture::from_handle(&handle))
            });
            entry.detail = Some(format!("{} · {}", quest.kind.label(), quest.path));
            entry.tint = Some(kind_tint(quest.kind.is_exploit()));
            entry.tint_highlight = Some(kind_tint_highlight(quest.kind.is_exploit()));
            if ctx.draft.is_tracked(quest.id) {
                entry.disabled = true;
                entry.mention = Some("déjà suivie".to_string());
            }
            entry
        })
        .collect();
    let mut field = design::autocomplete(&mut state.search)
        .placeholder("Ajouter une quête ou un exploit à suivre…")
        .width(width)
        .min_query_len(MIN_QUERY_LEN)
        // Aucune quête n'a de gemme de rareté : pas de colonne vide devant l'icône.
        .gem_column(false)
        .entries(&entries)
        .filters(&filters)
        .empty_filter_label("Aucune quête dans cette catégorie.")
        .log_name("options-quetes-ajout");
    if state.preview_open {
        field = field.preview_open(true);
    }
    let outcome = field.show(ui);
    if let Some(quest) = outcome.selected.and_then(|index| found.get(index)) {
        if !ctx.draft.is_tracked(quest.id) {
            ctx.draft.track(quest.id, default_reset(quest.kind));
            tracing::info!(quest = quest.id, "[options] quête suivie");
        }
    }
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

    // Le nom, dans la teinte de sa nature — vert quand tout le monde a validé.
    let text_left = icon_rect.right() + GAP;
    let text_width = (bar.left() - GAP - text_left).max(20.0);
    let label = entry
        .map(|e| e.name.clone())
        .unwrap_or_else(|| format!("Quête n° {id}"));
    let color = match entry {
        _ if complete => GREEN_TEXT,
        Some(e) => kind_tint(e.kind.is_exploit()),
        None => NAME,
    };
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
    });
    ui.add_space(ROW_GAP * 2.0);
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
    let tint = entry.map_or(Color32::WHITE, |e| kind_tint(e.kind.is_exploit()));
    match texture {
        Some(texture) => {
            painter.image(
                texture.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                // L'illustration garde ses couleurs : seul le glyphe de repli (masque blanc)
                // prend la teinte du type.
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
                tint,
            );
        }
    }
}
