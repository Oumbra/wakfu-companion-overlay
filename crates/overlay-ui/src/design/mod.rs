//! **Design system de l'overlay** — la couche qui transforme les captures préparées de
//! `assets/design-system/` en composants egui paramétrables, réutilisables et testés.
//!
//! Motivation (retour utilisateur 2026-09-09) : jusqu'ici chaque panneau redessinait ses propres
//! boutons à la main (`panels::options_modal` : sept constantes de couleur et un `chamfer` par
//! bouton), et chaque nouvelle taille de bouton demandait un **nouvel asset** découpé à la main,
//! libellé compris (`assets/design-system/large-button-cancel.png`, `large-button-validate.png`).
//! Résultat : refaire à chaque fois un travail déjà fait, et aucun endroit où corriger un défaut
//! une seule fois pour toute l'application.
//!
//! Répartition des rôles, à respecter :
//!
//! | Couche | Rôle | Ne fait PAS |
//! | --- | --- | --- |
//! | `design::assets` | manifeste : nom logique → fichier + découpage 9-slice | de la peinture |
//! | `design::nine_slice` | peindre une texture à n'importe quelle taille | connaître un composant |
//! | `design::fit` | inscrire une image de contenu dans sa boîte, à son rapport | choisir la boîte |
//! | `design::fonts` | enregistrer les polices embarquées auprès d'egui | mettre en page |
//! | `design::text` | le corps et la police d'un libellé | choisir quoi écrire |
//! | `design::tokens` | couleurs et métriques mesurées, partagées | de la mise en page |
//! | `design::components` | un composant = une API paramétrable + son comportement | de la logique métier |
//! | `panels::*` | mise en page, état applicatif | dessiner un bouton à la main |
//!
//! Un panneau qui a besoin d'un bouton écrit `ui.add(design::button("Valider"))`. S'il lui faut
//! quelque chose qu'aucun composant ne sait faire, la réponse est **d'étendre le composant**, pas
//! de repeindre à côté — c'est exactement ce que le skill `.claude/skills/ui-component/` outille.
//!
//! Textures : **un atlas unique** (`design::atlas`) pour tout le processus. L'overlay le téléverse
//! une fois (`frame::design_atlas_view`) et chaque fenêtre l'enregistre auprès de son renderer
//! (`DesignSystem::install`) — une copie GPU au total au lieu d'une par fenêtre (mesure du
//! 2026-12-02 : ~30 Mo par fenêtre évités, budget mémoire de 300 Mo, §8 du plan). Sans `install`
//! (harnais de rendu, exemples), `DesignSystem::get` compose et téléverse l'atlas dans le contexte.

pub mod assets;
pub mod atlas;
pub mod components;
pub mod fit;
pub mod fonts;
pub mod icons;
pub mod nine_slice;
pub mod text;
pub mod tokens;

use std::sync::Arc;

pub use assets::DsTexture;
pub use components::button::{button, Button, ButtonSize, ButtonState, ButtonVariant};
pub use components::checkbox::{checkbox, paint as paint_checkbox, Checkbox, CheckboxState};
pub use fit::{contain as contain_size, contain_rect};
pub use icons::DsIcon;
// Les trois fonctions de géométrie du repliable sont préfixées à la réexportation : `design::
// closed_height` ne dirait pas de quoi, et le jour où un second conteneur en aura une, le nom nu
// serait déjà pris.
pub use components::autocomplete::{
    autocomplete, Autocomplete, AutocompleteEntry, AutocompleteFilter, AutocompleteOutcome,
};
pub use components::collapsible::{
    closed_height as collapsible_closed_height, collapsible,
    content_width as collapsible_content_width, open_height as collapsible_open_height,
    Collapsible,
};
pub use components::confirm::{confirm_dialog, ConfirmChoice, ConfirmDialog};
pub use components::heading::{heading, Heading};
pub use components::icon::{icon, Icon};
pub use components::icon_button::{icon_button, IconButton, IconButtonState, IconContext};
pub use components::info_text::{info_text, InfoText, InfoTone};
pub use components::input::{input, Input, InputSize, InputState};
pub use components::item_slot::{
    border_ring as item_slot_border_ring, item_slot, paint_order as item_slot_paint_order,
    ItemRarity, ItemSlot, SelectionTone, SlotCount, SlotFrame, SlotGlyph, SlotLayer,
};
pub use components::label::{label, Label};
pub use components::legend_tile::{
    legend_tile, FrameLegend, LegendSide, LegendTile, LegendTileState,
};
pub use components::loader::{loader, Loader, LoaderSize};
pub use components::meter::{
    fill_corners as meter_fill_corners, meter, paint as paint_meter, Meter,
};
pub use components::pagination::{
    arrows_enabled as pagination_arrows_enabled, pagination, Pagination, PaginationOutcome,
    PaginationStep,
};
pub use components::panel::{panel, Panel, PanelZones};
pub use components::portrait::{
    paint as paint_portrait, paint_percent as paint_portrait_percent,
    percent_of as portrait_percent, portrait, Portrait, PortraitShape,
};
pub use components::scrim::{scrim, Scrim, ScrimLayer};
pub use components::scroll_area::{scroll_area, ScrollArea, ScrollAxis};
pub use components::select::{select, select_multi, Select, SelectState};
pub use components::separator::{separator, Separator};
pub use components::slider::{
    slider, snap_to_step as slider_snap_to_step, track_travel as slider_track_travel, Slider,
    SliderMark, SliderState,
};
pub use components::stepper::{stepper, Stepper};
pub use components::switch::{switch, Switch, SwitchState, SwitchVariant};
pub use components::table::{
    column_spans as table_column_spans, is_striped as table_is_striped, table, Table, TableAlign,
    TableBody, TableColumn, TableRow, TableWidth,
};
pub use components::tabs::{tabs, TabState, Tabs};
pub use components::tooltip::{tooltip, Tooltip, TooltipSide};
pub use components::window::{window, FooterClick, Window, WindowChrome};

/// Identifiant de mémorisation dans `egui::Context` — voir `DesignSystem::get`.
const MEMO_ID: &str = "wakfu-overlay-design-system";

/// Une image du design system **dans l'atlas** : la texture egui qui la porte, sa taille native et
/// son rectangle UV. `Copy` : trois champs plats, aucune poignée à compter.
///
/// Toute coordonnée de texture « locale » (`0..1` sur l'image seule, miroir compris : `1..0`) passe
/// par [`DsTex::uv_of`] avant d'entrer dans un `Mesh` — peindre avec `0..1` brut afficherait
/// l'atlas entier.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DsTex {
    pub id: egui::TextureId,
    /// Taille native, en pixels.
    pub size: egui::Vec2,
    /// Rectangle de l'image dans l'atlas, en coordonnées `0..1` de l'atlas.
    pub uv: egui::Rect,
}

impl DsTex {
    /// Taille native, en pixels — l'équivalent de `TextureHandle::size_vec2`.
    pub fn size_vec2(&self) -> egui::Vec2 {
        self.size
    }

    /// Convertit un rectangle UV local à l'image (`0..1`, éventuellement inversé) en UV d'atlas.
    pub fn uv_of(&self, local: egui::Rect) -> egui::Rect {
        let at = |p: egui::Pos2| {
            egui::pos2(
                self.uv.min.x + p.x * self.uv.width(),
                self.uv.min.y + p.y * self.uv.height(),
            )
        };
        egui::Rect::from_min_max(at(local.min), at(local.max))
    }

    /// L'image entière en `egui::Image`, à sa taille native (l'appelant peut la redimensionner).
    pub fn image(&self) -> egui::Image<'static> {
        egui::Image::new(egui::load::SizedTexture::new(self.id, self.size)).uv(self.uv)
    }
}

struct Inner {
    /// Garde l'atlas vivant quand il a été téléversé par ce contexte (repli sans GPU partagé :
    /// harnais de rendu, tests). `None` quand l'hôte l'a enregistré lui-même (`install`).
    _atlas: Option<egui::TextureHandle>,
    /// Indexé par `atlas::texture_slot` / `atlas::icon_slot` — d'abord les `DsTexture`, puis les
    /// `DsIcon`. **Deux registres** malgré une seule table : un fond se peint en 9-slice, un glyphe
    /// se met à l'échelle. Voir `design::icons`.
    entries: Vec<DsTex>,
}

/// Poignée sur les textures du design system. `Clone` bon marché (un `Arc`) : les composants la
/// récupèrent par `DesignSystem::get(ui.ctx())` à chaque frame sans surcoût mesurable.
#[derive(Clone)]
pub struct DesignSystem {
    inner: Arc<Inner>,
}

impl DesignSystem {
    /// Récupère l'instance associée à `ctx`, en la chargeant au premier appel si l'hôte ne l'a pas
    /// installée (`install`).
    ///
    /// La mémorisation passe par `Context::data` (données temporaires, jamais sérialisées). Le test
    /// « présent ? » et le chargement sont **séparés volontairement** : `Context::data_mut` prend le
    /// verrou d'écriture du contexte, et `Context::load_texture` le prend aussi — les imbriquer
    /// interbloquerait.
    pub fn get(ctx: &egui::Context) -> Self {
        let id = egui::Id::new(MEMO_ID);
        if let Some(existing) = ctx.data(|d| d.get_temp::<DesignSystem>(id)) {
            return existing;
        }
        let loaded = Self::load(ctx);
        ctx.data_mut(|d| d.insert_temp(id, loaded.clone()));
        loaded
    }

    /// Branche sur `ctx` l'atlas **déjà présent sur le GPU** sous `atlas` — la voie de l'overlay :
    /// une texture wgpu pour tout le processus (`frame::design_atlas_view`), enregistrée par chaque
    /// fenêtre auprès de son `egui_wgpu::Renderer`. Aucun décodage, aucun téléversement ici.
    pub fn install(ctx: &egui::Context, atlas: egui::TextureId) {
        let ds = Self::from_atlas(atlas, None);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(MEMO_ID), ds));
    }

    /// Compose l'atlas et le téléverse dans `ctx` — repli quand l'hôte n'a pas appelé `install`
    /// (harnais de rendu, exemples). Coûte une copie GPU de l'atlas par contexte.
    pub fn load(ctx: &egui::Context) -> Self {
        let handle = ctx.load_texture(
            "design-atlas",
            atlas::build_image(),
            egui::TextureOptions::LINEAR,
        );
        tracing::debug!(
            textures = DsTexture::ALL.len(),
            icones = DsIcon::ALL.len(),
            "design system chargé (atlas téléversé dans ce contexte)"
        );
        Self::from_atlas(handle.id(), Some(handle))
    }

    fn from_atlas(id: egui::TextureId, handle: Option<egui::TextureHandle>) -> Self {
        let layout = atlas::layout();
        let [aw, ah] = layout.size;
        let (aw, ah) = (aw as f32, ah as f32);
        let entries = layout
            .slots
            .iter()
            .map(|s| DsTex {
                id,
                size: egui::vec2(s.w as f32, s.h as f32),
                uv: egui::Rect::from_min_max(
                    egui::pos2(s.x as f32 / aw, s.y as f32 / ah),
                    egui::pos2((s.x + s.w) as f32 / aw, (s.y + s.h) as f32 / ah),
                ),
            })
            .collect();
        Self {
            inner: Arc::new(Inner {
                _atlas: handle,
                entries,
            }),
        }
    }

    /// Le glyphe `icon` dans l'atlas.
    pub fn icon(&self, icon: DsIcon) -> DsTex {
        self.inner.entries[atlas::icon_slot(icon)]
    }

    /// Copie **isolée** d'un glyphe (UV pleine), pour les composants qui attendent l'image entière
    /// d'une texture distante (`portrait`, `item_slot`) — les galeries et planches s'en servent comme
    /// icône factice. Téléversée une fois par contexte et par glyphe. Jamais sur le chemin de
    /// l'overlay : celui-ci passe par l'atlas ([`Self::icon`]).
    pub fn standalone_icon(ctx: &egui::Context, icon: DsIcon) -> egui::load::SizedTexture {
        let id = egui::Id::new((MEMO_ID, "standalone", icon.index()));
        if let Some(handle) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
            return egui::load::SizedTexture::from_handle(&handle);
        }
        let decoded = image::load_from_memory(icon.spec().bytes)
            .expect("glyphe du design system invalide — asset corrompu au build")
            .to_rgba8();
        let size = [decoded.width() as usize, decoded.height() as usize];
        let handle = ctx.load_texture(
            "design-glyphe-isole",
            egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw()),
            egui::TextureOptions::LINEAR,
        );
        ctx.data_mut(|d| d.insert_temp(id, handle.clone()));
        egui::load::SizedTexture::from_handle(&handle)
    }

    /// Taille native d'un glyphe, en pixels — celle à laquelle il a été détouré.
    pub fn icon_native_size(&self, icon: DsIcon) -> egui::Vec2 {
        self.icon(icon).size
    }

    /// Peint un glyphe dans `rect`, à l'échelle uniforme.
    ///
    /// Pas de 9-slice ici, et c'est tout l'intérêt d'avoir deux registres : figer des coins sur un
    /// glyphe de 27 px le déformerait dès qu'on le peint à 12, et il n'y a rien de périodique à
    /// répéter. C'est à l'appelant de lui donner un rectangle au bon rapport — voir
    /// `components::icon_button::glyph_fit`, le seul endroit qui calcule ce rapport.
    pub fn paint_icon(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        icon: DsIcon,
        tint: egui::Color32,
    ) {
        self.paint_icon_flipped(painter, rect, icon, tint, false);
    }

    /// Peint un glyphe, éventuellement **retourné horizontalement**.
    ///
    /// Le miroir existe parce que le jeu réutilise un même glyphe dans ses deux sens : les deux
    /// flèches de sa pagination sont le même triangle, l'une étant le reflet de l'autre. Le
    /// retournement se fait dans les coordonnées de texture — aucun second fichier, donc aucun
    /// doublon à retraiter le jour où le glyphe change.
    ///
    /// À n'employer que sur un glyphe **symétrique verticalement** : le miroir d'un « 2 » reste un
    /// miroir, pas un caractère.
    pub fn paint_icon_flipped(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        icon: DsIcon,
        tint: egui::Color32,
        mirrored: bool,
    ) {
        let (left, right) = if mirrored { (1.0, 0.0) } else { (0.0, 1.0) };
        let tex = self.icon(icon);
        let mut mesh = egui::Mesh::with_texture(tex.id);
        mesh.add_rect_with_uv(
            rect,
            tex.uv_of(egui::Rect::from_min_max(
                egui::pos2(left, 0.0),
                egui::pos2(right, 1.0),
            )),
            tint,
        );
        painter.add(egui::Shape::mesh(mesh));
    }

    /// La texture `texture` dans l'atlas.
    pub fn texture(&self, texture: DsTexture) -> DsTex {
        self.inner.entries[atlas::texture_slot(texture)]
    }

    /// Taille native de la texture, en pixels — la taille à laquelle elle a été capturée dans le
    /// jeu, donc la référence des gabarits (voir `components::button::ButtonSize`).
    pub fn native_size(&self, texture: DsTexture) -> egui::Vec2 {
        self.texture(texture).size
    }

    /// Pose la texture dans un emplacement **réservé plus tôt** par `Painter::add`.
    ///
    /// Un conteneur dont le cadre enveloppe un contenu de hauteur inconnue ne peut pas peindre son
    /// décor au moment où il le rencontre : il le poserait par-dessus son propre contenu. L'idiome
    /// egui est de réserver un emplacement, de mesurer, puis d'y écrire — c'est ce que fait
    /// `design::collapsible`.
    pub fn paint_to_slot(
        &self,
        painter: &egui::Painter,
        slot: egui::layers::ShapeIdx,
        rect: egui::Rect,
        texture: DsTexture,
        tint: egui::Color32,
    ) {
        painter.set(
            slot,
            nine_slice::shape(rect, &self.texture(texture), &texture.spec().slice, tint),
        );
    }

    /// Peint le glyphe **retourné verticalement**.
    ///
    /// Sert aux glyphes dont le jeu n'a qu'une orientation : le chevron d'un bloc repliable pointe
    /// vers le bas fermé et vers le haut ouvert, et le manifeste n'en porte qu'un. En fabriquer un
    /// second serait un asset par état, ce que le contrat interdit au même titre qu'un asset par
    /// taille.
    pub fn paint_flipped_y(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        icon: DsIcon,
        tint: egui::Color32,
    ) {
        let tex = self.icon(icon);
        let mut mesh = egui::Mesh::with_texture(tex.id);
        // UV inversées sur l'axe vertical : v0 en bas, v1 en haut.
        mesh.add_rect_with_uv(
            rect,
            tex.uv_of(egui::Rect::from_min_max(
                egui::pos2(0.0, 1.0),
                egui::pos2(1.0, 0.0),
            )),
            tint,
        );
        painter.add(egui::Shape::mesh(mesh));
    }

    /// Peint une **région** de la texture (`uv`, en coordonnées `0..1` de l'image) dans `rect`, à
    /// l'échelle uniforme.
    ///
    /// C'est le chemin d'une planche d'images (`DsTexture::LoaderSheet`) : le manifeste porte une
    /// texture par rôle, et une animation est un rôle — seize variantes `LoaderFrame00…15` seraient
    /// seize lignes pour dire la même chose. Le 9-slice ne s'applique pas : une cellule de planche
    /// n'a ni coin ni liseré à figer, elle se réduit comme un glyphe.
    pub fn paint_region(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        texture: DsTexture,
        uv: egui::Rect,
        tint: egui::Color32,
    ) {
        let tex = self.texture(texture);
        let mut mesh = egui::Mesh::with_texture(tex.id);
        mesh.add_rect_with_uv(rect, tex.uv_of(uv), tint);
        painter.add(egui::Shape::mesh(mesh));
    }

    /// Peint une texture du manifeste dans `rect`, en 9-slice, avec le découpage déclaré pour elle.
    /// C'est le seul chemin que doivent emprunter les composants — jamais `egui::Image::paint_at`,
    /// qui déformerait les coins.
    pub fn paint(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        texture: DsTexture,
        tint: egui::Color32,
    ) {
        nine_slice::paint(
            painter,
            rect,
            &self.texture(texture),
            &texture.spec().slice,
            tint,
        );
    }

    /// Peint `texture` en 9-slice dans `rect`, **les marges figées réduites par `scale`** — voir
    /// `nine_slice::shape_scaled`. C'est la voie d'un composant servi plus petit que sa capture
    /// (le switch à cases, 36 px pour une texture de 44) : coins, liseré et biseaux se réduisent
    /// ensemble, le corps s'étire sur ce qui reste, et la largeur reste libre.
    pub fn paint_scaled(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        texture: DsTexture,
        tint: egui::Color32,
        scale: f32,
    ) {
        nine_slice::paint_scaled(
            painter,
            rect,
            &self.texture(texture),
            &texture.spec().slice,
            tint,
            scale,
        );
    }
}
