//! **Champ d'autocomplétion** du design system — un champ de saisie, une bande de filtres, et un
//! panneau de suggestions.
//!
//! ```ignore
//! use overlay_ui::design;
//!
//! let issue = design::autocomplete(&mut state.saisie)
//!     .placeholder("Ajouter un objet à surveiller…")
//!     .width(560.0)
//!     .filters(&filtres)   // « Tout » en tête, puis les catégories PRÉSENTES
//!     .entries(&entrees)
//!     .log_name("alertes.ajout")
//!     .show(ui);
//! if let Some(index) = issue.selected {
//!     ajouter(&entrees[index]);
//! }
//! ```
//!
//! ## Une extension de `design::select`, pas un composant neuf
//!
//! Le panneau déplié reprend les jetons de **décor** de la liste de `select` : fond, bord, filet
//! de tête, surbrillance. C'est la même liste du jeu — il n'y avait pas de second relevé à faire.
//! Sa **rangée**, en revanche, est celle du web (35 px, marges de 10) : la liste du jeu n'a ni
//! gemme ni image à loger, et sa cadence de 28 px les collait — voir
//! [`tokens::AUTOCOMPLETE_ROW_HEIGHT`]. Ce que ce composant ajoute, et que `select` n'a pas : la
//! bande de filtres, une image par entrée, des entrées désactivées, et un seuil de déclenchement.
//!
//! ## Ce qui est porté du web, et assumé comme tel
//!
//! Le jeu n'a **pas** d'autocomplétion : aucune capture ne peut servir de référence. La géométrie
//! et le comportement viennent donc de `shared/wakfu-autocomplete` (dépôt `Oumbra/wakfu-companion`,
//! relevé le 2026-09-11), porté tel quel. C'est écrit dans `design/tokens.rs` à côté de chaque
//! valeur plutôt que laissé à deviner.
//!
//! Les cinq règles de comportement, qui ne se voient sur aucune capture :
//!
//! 1. **Rien avant [`tokens::AUTOCOMPLETE_MIN_QUERY_LEN`] caractères.** En dessous, le panneau ne
//!    s'ouvre pas — l'appelant n'a même pas à filtrer sa liste, le composant ne l'affiche pas.
//! 2. **Une entrée désactivée n'est pas sélectionnable** : grisée, sans surbrillance au survol,
//!    sautée par le clavier, et refusée par [`Autocomplete::show`] même si un clic l'atteignait.
//!    Trois barrières, parce qu'une seule finit toujours par être contournée.
//! 3. **Un filtre actif restreint la liste** à sa seule catégorie.
//! 4. **La bande se calcule sur la liste NON filtrée** — c'est-à-dire sur ce que l'appelant passe à
//!    [`Autocomplete::filters`], qu'il construit sans tenir compte du filtre actif. Elle doit rester
//!    entière quand le filtre ne laisse rien passer, sinon le bouton qui permettrait de le relâcher
//!    disparaîtrait avec les résultats, et l'utilisateur resterait coincé devant une liste vide.
//!    Dans ce cas le panneau affiche [`Autocomplete::empty_filter_label`] à la place des rangées.
//! 5. **Après une sélection** : le champ se vide, le panneau se ferme, et l'entrée active repart
//!    à la première. **Le filtre, lui, reste** — voir la règle suivante. Un champ de **saisie
//!    assistée** ([`Autocomplete::fill_on_select`]) inverse la première moitié : le libellé choisi
//!    reste dans le champ, qui garde son focus. Dans les deux cas le **texte libre est accepté** —
//!    le composant ne valide rien et n'efface jamais ce qui ne correspond à aucune entrée.
//! 6. **Le filtre choisi vaut pour toute la session** — écart au web, demandé le 2026-09-15. Qui
//!    filtre sur « Ressources » pour ajouter une alerte va en ajouter plusieurs : remettre le
//!    filtre à « Tout » après chaque choix lui redemandait le même clic à chaque objet. Il est
//!    donc mémorisé sous une clé tirée de [`Autocomplete::log_name`] — stable d'une ouverture de
//!    la fenêtre à l'autre, et perdue avec le processus, c'est-à-dire « tant que l'overlay n'est
//!    pas fermé ». Ce que la remise à zéro du web évitait (un filtre oublié qui vide une recherche
//!    sans rapport) est écarté autrement : **un filtre dont la catégorie a quitté la bande se
//!    relâche de lui-même**. La bande dit exactement quelles catégories les résultats courants
//!    portent (règle 4) ; une catégorie absente de la bande ne peut que vider le panneau, et sans
//!    son bouton l'utilisateur n'aurait même plus de quoi la relâcher.
//!
//! ## Deux écarts au contrat, assumés
//!
//! **`show` plutôt que `impl Widget`** (§1). Une `egui::Response` ne peut pas dire *quelle* entrée a
//! été choisie, et la ressortir par un `&mut` en paramètre est précisément la maladresse que §6
//! reproche ailleurs. Même raison que pour les conteneurs (§1 bis), sur un composant qui n'en est
//! pas un : [`AutocompleteOutcome`] porte la `Response` **et** l'indice choisi.
//!
//! **Des textures en paramètre** (§1). La gemme de rareté et l'image d'un objet sont du **contenu**,
//! pas du décor : elles viennent du CDN `wakassets` par `RemoteIconStore`, le design system ne les
//! possède pas et ne peut pas les résoudre. Elles arrivent donc par [`AutocompleteEntry`], au même
//! titre que le libellé. Le décor du composant, lui (socle du champ, loupe), reste résolu en
//! interne par `DesignSystem::get`.
//!
//! Elles arrivent en [`egui::load::SizedTexture`], **taille native comprise** : tout ce qui vient
//! du CDN est peint à son rapport ([`crate::design::fit`]). Une gemme fait 13 × 20, et un monstre
//! servi par `wakassets/monsterIllustrations` est une bannière rectangulaire — les deux étaient
//! écrasés en carré, la gemme jusqu'au 2026-09-12 (« très fortement agrandies et aplaties »),
//! l'image jusqu'au 2026-09-17 (« les images provenant de `wakassets/monsterIllustrations` sont
//! déformées »). Le champ `gem_size`, qui portait la taille de la gemme à côté de sa texture et
//! qu'un appelant pouvait donc oublier, a disparu dans la même correction : la taille ne se sépare
//! plus de la texture.
//!
//! ## Ce que le composant ne fait PAS
//!
//! Il ne **valide** rien : ce qui est tapé reste ce qui est tapé, et un texte qui ne correspond à
//! aucune suggestion sort du champ tel quel. Les suggestions sont une aide à la saisie, jamais une
//! liste fermée — pour une liste fermée, c'est [`design::select`](super::select).
//!
//! Il ne cherche rien. L'appelant lui passe des entrées déjà trouvées, déjà triées, déjà marquées
//! « déjà suivi » — le composant ne connaît ni catalogue, ni `overlay_engine`, ni ce qu'est un
//! objet Wakfu. Une entrée n'est pour lui qu'un libellé, deux images facultatives, une clé de
//! catégorie et un drapeau. C'est ce qui lui permettra de servir aussi bien la page Alertes
//! (domaine « objets ») que le formulaire d'ajout au Suivi (objets **et** monstres) : le domaine
//! n'est pas un paramètre du composant, c'est simplement ce que l'appelant décide de lui donner.

use egui::emath::GuiRounding as _;
use egui::{load::SizedTexture, Align2, Response, Sense, Ui, Vec2};

use crate::design::components::icon_button::glyph_fit;
use crate::design::{fit, text, tokens, DesignSystem, DsIcon, InputSize};

/// Une suggestion affichée par le panneau.
///
/// `gem` et `image` sont des textures **de contenu** (voir la doc de module) : leur absence n'est
/// pas une erreur, la rangée se peint sans elles.
#[derive(Clone, Debug)]
pub struct AutocompleteEntry {
    /// Ce qui s'affiche. Le composant ne connaît pas le nom « réel » de l'objet, seulement celui-ci.
    pub label: String,
    /// À quelle catégorie l'entrée appartient — comparée telle quelle à celle d'un filtre. Le
    /// composant n'interprète pas cette valeur, il l'égale.
    pub category: u16,
    /// La gemme de rareté, peinte à son rapport natif dans une boîte carrée — sa taille vient avec
    /// elle (une gemme du jeu fait 13 × 20, pas un carré).
    pub gem: Option<SizedTexture>,
    /// L'image de l'objet ou du monstre, nue : dans ce panneau la rareté est portée par la gemme,
    /// un cadre de rareté ferait doublon. Peinte à son rapport elle aussi — voir la doc de module.
    pub image: Option<SizedTexture>,
    /// Déjà dans la liste cible : grisée, non sélectionnable, sans surbrillance.
    pub disabled: bool,
    /// Mention alignée à droite (« déjà suivi »), affichée seulement si l'entrée est désactivée.
    pub mention: Option<String>,
    /// **Une action propre à la rangée**, peinte à sa droite — l'icône « recette » du Suivi
    /// (`.wakfu-autocomplete-recipe-btn` côté web, `tracker.recipeTooltip`).
    ///
    /// Elle vit DANS la rangée et non à côté du champ, parce qu'elle porte sur *une* suggestion :
    /// suivre les ingrédients de cet objet-là plutôt que l'objet lui-même. Sans elle, l'onglet Suivi
    /// devait la peindre par-dessus le panneau, à des coordonnées recalculées à la main.
    ///
    /// **Sans socle**, contrairement à [`design::icon_button`](super::icon_button) : une plaque de
    /// bouton dans une rangée de liste ferait un second niveau de relief là où le jeu n'en met pas.
    /// Le glyphe porte seul son état — [`tokens::AUTOCOMPLETE_ACTION_IDLE`] au repos,
    /// [`tokens::AUTOCOMPLETE_ACTION_HOVERED`] sous le pointeur, avec la main.
    pub action: Option<DsIcon>,
    /// L'infobulle de [`AutocompleteEntry::action`] — sans elle, le glyphe reste une énigme.
    pub action_tooltip: Option<String>,
    /// **Un texte secondaire**, grisé et aligné à droite (2026-11-30) : le type et le chemin d'une
    /// quête, que son seul nom ne distingue pas toujours d'une homonyme. Coupé par « … » au-delà
    /// de la moitié de la rangée ; le libellé, lui, s'arrête avant. Ni sur une entrée désactivée
    /// (sa mention prend la place), ni avec une action.
    pub detail: Option<String>,
    /// **Une teinte propre à l'entrée** (2026-11-30), posée sur son libellé seul — jamais sur son
    /// image, qui garde ses couleurs : le code couleur quêtes / exploits d'Options › Suivi ›
    /// Quêtes. `None` (défaut) : libellé dans la couleur du jeu — aucun autre appelant ne change.
    /// Ignorée sur une entrée désactivée, que le gris doit continuer de dire « déjà suivie ».
    pub tint: Option<egui::Color32>,
    /// **La teinte de l'entrée sur la rangée surlignée** (2026-11-30) : le beige du survol
    /// (`SELECT_ROW_HIGHLIGHT`) est trop clair pour une teinte pâle — un bleu pâle y tombe sous
    /// 2:1 de contraste. L'appelant fournit donc une variante foncée pour cette rangée. `None`
    /// (défaut) : la rangée surlignée garde [`AutocompleteEntry::tint`].
    pub tint_highlight: Option<egui::Color32>,
}

impl AutocompleteEntry {
    /// Une entrée minimale : un libellé et sa catégorie. Le reste se pose par les champs publics.
    pub fn new(label: impl Into<String>, category: u16) -> Self {
        Self {
            label: label.into(),
            category,
            gem: None,
            image: None,
            disabled: false,
            mention: None,
            action: None,
            action_tooltip: None,
            detail: None,
            tint: None,
            tint_highlight: None,
        }
    }
}

/// Un bouton de la bande de filtres.
#[derive(Clone, Debug)]
pub struct AutocompleteFilter {
    /// `None` = le bouton « Tout », qui relâche le filtre. **Ce n'est pas une catégorie** : c'est
    /// la remise à zéro, et il est actif tant qu'aucun filtre ne l'est.
    pub category: Option<u16>,
    /// L'icône du filtre — contenu, comme les images d'entrée (voir la doc de module), taille
    /// native comprise.
    pub icon: Option<SizedTexture>,
    /// Zone de `icon` à peindre, en UV. Toute la texture par défaut ; un glyphe du design system
    /// n'en occupe qu'une case de l'atlas — voir [`AutocompleteFilter::design_icon`].
    pub icon_uv: egui::Rect,
    /// Infobulle du bouton.
    pub tooltip: String,
    /// Teinte de l'icône (2026-11-30) — la même que les entrées de la catégorie, pour que le
    /// filtre et ses suggestions se reconnaissent. `None` (défaut) : icône blanche, comme avant.
    pub tint: Option<egui::Color32>,
    /// Teinte de l'icône sur la case surlignée (actif ou survol) — voir
    /// [`AutocompleteEntry::tint_highlight`]. `None` (défaut) : [`AutocompleteFilter::tint`].
    pub tint_highlight: Option<egui::Color32>,
}

/// Toute la texture, en UV.
const FULL_UV: egui::Rect = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));

impl AutocompleteFilter {
    /// Le bouton « Tout ».
    pub fn all(tooltip: impl Into<String>, icon: Option<SizedTexture>) -> Self {
        Self {
            category: None,
            icon,
            icon_uv: FULL_UV,
            tooltip: tooltip.into(),
            tint: None,
            tint_highlight: None,
        }
    }

    /// Un bouton de catégorie.
    pub fn category(category: u16, tooltip: impl Into<String>, icon: Option<SizedTexture>) -> Self {
        Self {
            category: Some(category),
            icon,
            icon_uv: FULL_UV,
            tooltip: tooltip.into(),
            tint: None,
            tint_highlight: None,
        }
    }

    /// Prend pour icône un glyphe du design system (une case de l'atlas partagé).
    pub fn design_icon(mut self, icon: crate::design::DsTex) -> Self {
        self.icon = Some(SizedTexture::new(icon.id, icon.size));
        self.icon_uv = icon.uv;
        self
    }

    /// Teinte l'icône du filtre — voir [`AutocompleteFilter::tint`].
    pub fn tinted(mut self, tint: egui::Color32, on_highlight: egui::Color32) -> Self {
        self.tint = Some(tint);
        self.tint_highlight = Some(on_highlight);
        self
    }
}

/// Ce que rend [`Autocomplete::show`] — voir « deux écarts au contrat » dans la doc de module.
pub struct AutocompleteOutcome {
    /// La réponse du CHAMP, pas du panneau : c'est elle qui porte le focus et le survol du contrôle.
    pub response: Response,
    /// Indice, dans la liste passée à [`Autocomplete::entries`], de l'entrée choisie à cette frame.
    /// Jamais une entrée désactivée.
    pub selected: Option<usize>,
    /// Indice de l'entrée dont l'**action** ([`AutocompleteEntry::action`]) vient d'être cliquée.
    ///
    /// Distinct de [`AutocompleteOutcome::selected`] et **exclusif** : cliquer l'action n'a jamais
    /// choisi l'entrée. Les deux gestes sont dans la même rangée mais ne veulent pas dire la même
    /// chose — « suivre cet objet » d'un côté, « suivre ses ingrédients » de l'autre.
    pub action_on: Option<usize>,
}

/// Construit un champ d'autocomplétion sur `query`. Point d'entrée unique — voir la doc de module.
pub fn autocomplete(query: &mut String) -> Autocomplete<'_> {
    Autocomplete::new(query)
}

pub struct Autocomplete<'a> {
    query: &'a mut String,
    entries: &'a [AutocompleteEntry],
    filters: &'a [AutocompleteFilter],
    placeholder: Option<String>,
    empty_filter_label: String,
    width: Option<f32>,
    min_query_len: usize,
    max_visible_rows: usize,
    enabled: bool,
    search_icon: bool,
    gem_column: bool,
    fill_on_select: bool,
    log_name: Option<String>,
    forced_open: Option<bool>,
    forced_active: Option<usize>,
    forced_filter: Option<Option<u16>>,
}

const AUCUNE_ENTREE: &[AutocompleteEntry] = &[];
const AUCUN_FILTRE: &[AutocompleteFilter] = &[];

impl<'a> Autocomplete<'a> {
    pub fn new(query: &'a mut String) -> Self {
        Self {
            query,
            entries: AUCUNE_ENTREE,
            filters: AUCUN_FILTRE,
            placeholder: None,
            empty_filter_label: "Aucun résultat dans cette catégorie".to_owned(),
            width: None,
            min_query_len: tokens::AUTOCOMPLETE_MIN_QUERY_LEN,
            max_visible_rows: tokens::AUTOCOMPLETE_MAX_VISIBLE_ROWS,
            enabled: true,
            search_icon: true,
            gem_column: true,
            fill_on_select: false,
            log_name: None,
            forced_open: None,
            forced_active: None,
            forced_filter: None,
        }
    }

    /// Les suggestions, **déjà cherchées et déjà triées** par l'appelant — le composant ne cherche
    /// rien (voir la doc de module).
    pub fn entries(mut self, entries: &'a [AutocompleteEntry]) -> Self {
        self.entries = entries;
        self
    }

    /// Réserve (défaut) ou non la colonne de la gemme de rareté devant l'image. Une liste qui n'a
    /// **jamais** de gemme (quêtes, exploits) la retire : sans quoi chaque rangée commence par
    /// un blanc de 20 points. Choix de l'appelant et non déduit des entrées : une liste d'objets
    /// dont seuls des monstres (sans gemme) répondent ne doit pas se décaler d'une frappe à l'autre.
    pub fn gem_column(mut self, gem_column: bool) -> Self {
        self.gem_column = gem_column;
        self
    }

    /// La bande de filtres, dans l'ordre d'affichage, **calculée sur la liste NON filtrée**. Vide :
    /// pas de bande du tout.
    pub fn filters(mut self, filters: &'a [AutocompleteFilter]) -> Self {
        self.filters = filters;
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// Le message affiché quand le filtre actif ne laisse passer aucune entrée.
    pub fn empty_filter_label(mut self, label: impl Into<String>) -> Self {
        self.empty_filter_label = label.into();
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Longueur minimale de la requête. Le défaut est celui du web ; le baisser ouvre le panneau
    /// plus tôt, au prix d'une liste plus longue à parcourir.
    pub fn min_query_len(mut self, len: usize) -> Self {
        self.min_query_len = len;
        self
    }

    /// Nombre de rangées visibles avant que la liste ne défile.
    pub fn max_visible_rows(mut self, rows: usize) -> Self {
        self.max_visible_rows = rows.max(1);
        self
    }

    /// **La loupe en tête de champ** — `true` par défaut, l'apparence de la barre de recherche du
    /// jeu.
    ///
    /// À passer à `false` quand le champ n'est pas une recherche mais **une saisie qui se
    /// complète** : le nom d'un personnage s'écrit, il ne se cherche pas, et une loupe y annonce
    /// l'inverse de ce que le champ fait (demande utilisateur du 2026-09-16, onglet Personnages).
    /// Deux champs à loupe sur le même écran, dont un qui n'en est pas une, ne se distinguent plus
    /// que par leur texte d'invite.
    ///
    /// Ne touche qu'au décor : le seuil, le panneau et le clavier sont les mêmes des deux côtés.
    pub fn search_icon(mut self, search_icon: bool) -> Self {
        self.search_icon = search_icon;
        self
    }

    /// **Ce qu'une sélection fait du champ** — `false` par défaut : il se vide (règle 5), parce
    /// qu'un champ d'AJOUT a fini son travail dès que l'entrée est passée à la liste, et qu'on en
    /// ajoute rarement une seule.
    ///
    /// À passer à `true` quand la valeur choisie **est** ce que le champ doit porter : le nom d'un
    /// personnage, choisi parmi ceux que le journal a vus, reste dans le champ et part avec le
    /// formulaire. Le champ garde alors son focus — il n'y a rien à saisir ensuite, mais il y a
    /// peut-être quelque chose à corriger.
    ///
    /// **Dans les deux cas, le texte libre reste possible** : le composant ne valide rien, il
    /// n'efface pas ce qui ne correspond à aucune entrée, et `AutocompleteOutcome::selected` vaut
    /// simplement `None`. Un nom que le journal n'a jamais vu se tape et s'utilise comme un autre.
    pub fn fill_on_select(mut self, fill_on_select: bool) -> Self {
        self.fill_on_select = fill_on_select;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn log_name(mut self, name: impl Into<String>) -> Self {
        self.log_name = Some(name.into());
        self
    }

    /// Force l'ouverture du panneau — **réservé à la galerie et aux captures** : en rendu offscreen
    /// aucun champ n'a le focus, donc rien ne s'ouvrirait jamais.
    pub fn preview_open(mut self, open: bool) -> Self {
        self.forced_open = Some(open);
        self
    }

    /// Force l'entrée active — même usage que [`Autocomplete::preview_open`].
    pub fn preview_active(mut self, index: usize) -> Self {
        self.forced_active = Some(index);
        self
    }

    /// Force le filtre actif — même usage que [`Autocomplete::preview_open`].
    pub fn preview_filter(mut self, filter: Option<u16>) -> Self {
        self.forced_filter = Some(filter);
        self
    }

    /// Les indices, dans `self.entries`, que le filtre actif laisse passer.
    ///
    /// Des INDICES et non des références : c'est l'indice de la liste d'origine que
    /// [`AutocompleteOutcome::selected`] rend, pour que l'appelant retrouve son entrée sans avoir à
    /// refaire le filtrage de son côté.
    fn visible(&self, filter: Option<u16>) -> Vec<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| filter.is_none_or(|category| entry.category == category))
            .map(|(index, _)| index)
            .collect()
    }

    pub fn show(self, ui: &mut Ui) -> AutocompleteOutcome {
        let width = self.width.unwrap_or_else(|| ui.available_width());
        let name = self
            .log_name
            .clone()
            .unwrap_or_else(|| "autocomplete".to_owned());

        let field = egui::widgets::Widget::ui(
            {
                // La barre de recherche du jeu, pas le champ de formulaire : 28 px, loupe en
                // miroir, croix d'effacement — voir `InputSize::Search` et `Input::clearable`.
                let mut input = crate::design::input(self.query)
                    .size(InputSize::Search)
                    .clearable(true)
                    .width(width)
                    .enabled(self.enabled);
                if self.search_icon {
                    input = input.leading_icon(DsIcon::Search);
                }
                if let Some(placeholder) = self.placeholder.clone() {
                    input = input.placeholder(placeholder);
                }
                input
            },
            ui,
        );

        // État d'INTERACTION, en mémoire egui indexée sur l'id du widget — comme `design::select`,
        // et pour la même raison : ce n'est pas de l'état applicatif (le contrat en interdit au
        // composant), c'est du même ordre que « ce widget a le focus ». L'appelant n'a rien à
        // stocker et rien à remettre à zéro.
        let active_id = field.id.with("ds-autocomplete-active");
        // **Le filtre ne vit PAS sur l'id du champ**, contrairement au reste de cet état (règle 6).
        // Cet id est un identifiant AUTOMATIQUE d'egui, tiré du rang du widget dans son parent : il
        // change dès qu'un widget apparaît avant lui, et la mémoire du filtre tomberait avec lui.
        // `log_name` est le seul nom stable dont le composant dispose — « alertes.ajout » et
        // « suivi.ajout » gardent ainsi chacun le sien pour toute la session. Sans `log_name`,
        // repli sur l'id du champ : deux champs anonymes partageraient sinon la même mémoire.
        let filter_id = match self.log_name.as_deref() {
            Some(nom) => egui::Id::new(("ds-autocomplete-filter", nom)),
            None => field.id.with("ds-autocomplete-filter"),
        };
        let mut active = self
            .forced_active
            .unwrap_or_else(|| ui.data(|d| d.get_temp::<usize>(active_id).unwrap_or(0)));
        let mut filter = self
            .forced_filter
            .unwrap_or_else(|| ui.data(|d| d.get_temp::<Option<u16>>(filter_id).unwrap_or(None)));

        // Une frappe remet l'entrée active à la première : sinon Entrée validerait un objet que la
        // nouvelle recherche n'affiche peut-être plus.
        if field.changed() {
            active = 0;
        }

        // **Le seuil.** Il se compte en CARACTÈRES, pas en octets : « clé » fait trois caractères et
        // quatre octets, et doit déclencher la recherche comme n'importe quel mot de trois lettres.
        let assez_long = self.query.chars().count() >= self.min_query_len;

        // **Le panneau survit à la perte de focus tant que le pointeur est dessus.**
        //
        // Un clic sur une suggestion se joue en deux frames : l'APPUI, qui retire le focus au champ
        // (le pointeur est sur le panneau, pas sur lui), et le RELÂCHEMENT, seul moment où egui
        // rend `clicked()` vrai. Une condition d'ouverture réduite à `field.has_focus()` ferme donc
        // le panneau à l'appui : la rangée n'est plus peinte à la frame suivante, son `clicked()`
        // n'arrive jamais, et **aucune suggestion n'est cliquable** — le défaut remonté le
        // 2026-09-12 (« le champ d'auto-complétion ne semblait pas fonctionner »).
        //
        // Le rectangle du panneau de la frame PRÉCÉDENTE sert de second ancrage : il est mémorisé
        // à chaque peinture et effacé dès que le panneau se ferme, pour qu'un rectangle périmé ne
        // puisse pas le rouvrir au simple passage de la souris.
        let panel_rect_id = field.id.with("ds-autocomplete-panel-rect");
        let dernier_panneau: Option<egui::Rect> = ui.data(|d| d.get_temp(panel_rect_id));
        let sur_le_panneau = match (dernier_panneau, ui.input(|i| i.pointer.interact_pos())) {
            (Some(rect), Some(pos)) => rect.contains(pos),
            _ => false,
        };
        // **Entrée retire le focus au champ AVANT que le panneau ne la lise.** Un `TextEdit` à
        // une ligne rend le focus sur sa touche de retour (`return_key`, voir egui), et il est
        // peint avant ce bloc : à la frame d'Entrée, `has_focus()` est déjà faux. Sans ce
        // rattrapage, la touche fermait le panneau sans rien choisir — le test au clavier
        // (`options_alertes_les_fleches_font_defiler_la_liste`) l'a montré le 2026-09-12 au soir,
        // aucun test n'ayant validé une suggestion autrement qu'au clic jusque-là. Le champ compte
        // donc comme focalisé pendant la frame où Entrée vient de le lui reprendre.
        let entree = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let au_clavier = field.has_focus() || (entree && field.lost_focus());
        let open = self.forced_open.unwrap_or(
            self.enabled
                && assez_long
                && !self.entries.is_empty()
                && (au_clavier || sur_le_panneau),
        );

        let mut selected = None;
        let mut action_on = None;
        let mut panel_rect = None;
        if open {
            // **Le garde-fou de la mémorisation** (règle 6) : un filtre dont la catégorie n'est
            // plus dans la bande se relâche. La bande porte les catégories des résultats courants
            // (règle 4) ; celle qui n'y est pas ne laisserait passer aucune entrée, et son bouton
            // n'étant plus peint, rien ne dirait à l'utilisateur ce qui vide son panneau. Le
            // forçage de galerie est exempté : `preview_filter` montre EXPRÈS un filtre sans
            // résultat, c'est son objet.
            if self.forced_filter.is_none()
                && filter.is_some_and(|categorie| {
                    !self.filters.iter().any(|f| f.category == Some(categorie))
                })
            {
                filter = None;
                active = 0;
            }
            let mut visible = self.visible(filter);
            if active >= visible.len() {
                active = 0;
            }

            // Le clavier AVANT le panneau : les touches sont consommées pour que le champ de saisie
            // ne les reçoive pas (↑/↓ y déplaceraient le curseur, Échap y annulerait l'édition).
            //
            // **Une flèche fait aussi défiler.** Sans ça, l'entrée active sort de la fenêtre des
            // cinq rangées visibles dès la sixième, et l'utilisateur valide à l'aveugle une entrée
            // qu'il ne voit pas — défaut remonté le 2026-09-12 au soir. C'est le `scrollIntoView
            // ({ block: 'nearest' })` de `moveActive()` côté web : le panneau ne défile que du
            // strict nécessaire pour ramener la rangée en vue, jamais pour la centrer.
            let mut suivre_au_clavier = false;
            if self.forced_open.is_none() && au_clavier {
                if let Some(delta) = fleche(ui) {
                    active = suivante(&visible, self.entries, active, delta);
                    suivre_au_clavier = true;
                }
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                    match visible.get(active) {
                        Some(&index) if !self.entries[index].disabled => selected = Some(index),
                        // Rien à choisir (entrée désactivée, filtre vide) : le champ reprend le
                        // focus que le `TextEdit` vient de rendre, et le panneau reste ouvert —
                        // comme sur le web, où Entrée sur une entrée désactivée ne fait rien.
                        _ => field.request_focus(),
                    }
                }
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                    // Ferme le panneau SANS vider le champ : la saisie reste, le panneau se rouvre
                    // à la frappe suivante.
                    field.surrender_focus();
                }
            }

            let outcome = self.paint_panel(
                ui,
                &field,
                width,
                &visible,
                active,
                suivre_au_clavier,
                filter,
                &name,
            );
            panel_rect = Some(outcome.panel_rect);
            if let Some(index) = outcome.clicked_filter {
                // Recliquer le filtre actif le relâche.
                filter = if filter == index { None } else { index };
                active = 0;
                visible = self.visible(filter);
                let _ = &visible;
                // **Le champ reprend le focus que le clic vient de lui retirer.** Un bouton de
                // filtre est dans le panneau, pas dans le champ : l'appui le défocalise, et le
                // panneau ne tenait plus que par le pointeur posé dessus — il se refermait dès que
                // la souris s'en écartait, et la frappe suivante tombait dans le vide. Mesuré sur
                // `tests/autocomplete_filtre.rs` : la capture d'après-clic ne montrait plus qu'un
                // champ nu. Même rattrapage que pour Entrée sur une entrée désactivée, plus bas.
                field.request_focus();
            }
            if let Some(index) = outcome.hovered_row {
                active = index;
            }
            if let Some(index) = outcome.clicked_row {
                selected = Some(index);
            }
            if let Some(index) = outcome.clicked_action {
                action_on = Some(index);
            }
        }

        if let Some(index) = selected {
            tracing::debug!(
                component = "autocomplete",
                name,
                entree = %self.entries[index].label,
                "entrée choisie"
            );
            // Les effets d'une sélection — voir la doc de module. **Le filtre n'en fait pas
            // partie** : il est gardé pour la session (règle 6), parce qu'on n'ajoute presque
            // jamais un seul objet d'une catégorie.
            //
            // `fill_on_select` décide du sort du champ : vidé pour un champ d'ajout, rempli du
            // libellé choisi pour une saisie assistée, qui garde alors son focus — c'est la valeur
            // du formulaire, elle reste corrigeable.
            if self.fill_on_select {
                let label = self.entries[index].label.clone();
                self.query.clear();
                self.query.push_str(&label);
            } else {
                self.query.clear();
                field.surrender_focus();
            }
            active = 0;
        }

        ui.data_mut(|d| {
            d.insert_temp(active_id, active);
            d.insert_temp(filter_id, filter);
            match panel_rect {
                Some(rect) => {
                    d.insert_temp(panel_rect_id, rect);
                }
                None => d.remove::<egui::Rect>(panel_rect_id),
            }
        });

        AutocompleteOutcome {
            response: field,
            selected,
            action_on,
        }
    }

    /// Peint le panneau déplié et rend ce qui y a été touché.
    #[allow(clippy::too_many_arguments)]
    fn paint_panel(
        &self,
        ui: &mut Ui,
        field: &Response,
        width: f32,
        visible: &[usize],
        active: usize,
        suivre_au_clavier: bool,
        filter: Option<u16>,
        name: &str,
    ) -> PanelOutcome {
        let pad = tokens::AUTOCOMPLETE_PANEL_PAD;
        let bar = if self.filters.is_empty() {
            0.0
        } else {
            tokens::AUTOCOMPLETE_FILTER_BAR_HEIGHT
        };
        let rows = visible.len().min(self.max_visible_rows).max(1) as f32;
        let corps = if visible.is_empty() {
            tokens::AUTOCOMPLETE_EMPTY_HEIGHT
        } else {
            rows * tokens::AUTOCOMPLETE_ROW_HEIGHT
        };
        // **Au pixel.** Le champ peut tomber sur une demi-ligne (sa hauteur et celle de ce qui le
        // précède ne sont pas toutes paires) : le panneau hériterait du demi-pixel, et tout ce qui
        // se peint dedans avec lui — mesuré sur la capture, le rail de la barre y perdait son
        // pixel de débord à chaque bout dans une rangée à moitié couverte.
        let panel_rect = egui::Rect::from_min_size(
            egui::pos2(
                field.rect.left(),
                field.rect.bottom() + tokens::AUTOCOMPLETE_PANEL_GAP,
            ),
            Vec2::new(width, 2.0 * pad + bar + corps),
        )
        .round_to_pixels(ui.pixels_per_point());

        let mut outcome = PanelOutcome {
            panel_rect,
            clicked_filter: None,
            hovered_row: None,
            clicked_row: None,
            clicked_action: None,
        };
        // `Area` au premier plan, exactement comme `design::select` : le panneau sort du flux, donc
        // ni le widget suivant ne le recouvre, ni son ouverture ne décale la mise en page.
        //
        // **L'identifiant dérive du CHAMP, jamais du `Ui` parent** : deux autocomplétions posées
        // dans le même parent partageraient sinon le même id d'`Area` et de rangées — egui le
        // signale en rouge par-dessus le rendu (« First use of widget ID … »), et les deux
        // panneaux se disputeraient le même état.
        egui::Area::new(field.id.with("ds-autocomplete-popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(panel_rect.min)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                ui.set_min_size(panel_rect.size());
                let painter = ui.painter();
                painter.rect_filled(panel_rect, tokens::SELECT_RADIUS, tokens::SELECT_LIST_FILL);
                painter.rect_stroke(
                    panel_rect,
                    tokens::SELECT_RADIUS,
                    egui::Stroke::new(2.0, tokens::SELECT_LIST_BORDER),
                    egui::StrokeKind::Inside,
                );

                let mut y = panel_rect.top() + pad;
                if bar > 0.0 {
                    let bar_rect = egui::Rect::from_min_size(
                        egui::pos2(panel_rect.left() + pad, y),
                        Vec2::new(width - 2.0 * pad, bar),
                    );
                    outcome.clicked_filter =
                        self.paint_filters(ui, field.id, bar_rect, filter, name);
                    y += bar;
                }

                if visible.is_empty() {
                    ui.painter().text(
                        egui::pos2(
                            panel_rect.center().x,
                            y + tokens::AUTOCOMPLETE_EMPTY_HEIGHT / 2.0,
                        ),
                        Align2::CENTER_CENTER,
                        &self.empty_filter_label,
                        text::label_font(ui.ctx(), tokens::AUTOCOMPLETE_MENTION_FONT_SIZE),
                        tokens::TEXT_DISABLED,
                    );
                    return;
                }

                let liste = egui::Rect::from_min_size(
                    egui::pos2(panel_rect.left() + pad, y),
                    Vec2::new(width - 2.0 * pad, corps),
                );
                let mut contenu = ui.new_child(egui::UiBuilder::new().max_rect(liste));
                // **Rangées jointives** : la hauteur du panneau vaut `rangées × 35`, sans
                // interligne. L'espacement vertical hérité du thème (3 px) s'ajouterait à chaque
                // `allocate_exact_size` et pousserait la dernière rangée SOUS le fond du panneau —
                // défaut observé sur la galerie, le libellé de la quatrième rangée y était coupé
                // en deux.
                contenu.spacing_mut().item_spacing = Vec2::ZERO;
                if visible.len() > self.max_visible_rows {
                    // Au-delà de `max_visible_rows`, la liste défile au lieu de s'étirer — sinon le
                    // panneau finirait par sortir de la fenêtre du jeu.
                    //
                    // **Seulement dans ce cas** : une `ScrollArea` demande un repeint tant que son
                    // décalage s'anime, et un harnais offscreen (`Harness::run`) tourne alors
                    // jusqu'à sa limite d'étapes sans jamais converger. Une liste qui tient
                    // entièrement n'a rien à faire défiler, donc rien à animer.
                    //
                    // **La barre : celle du web.** Le style d'egui par défaut la faisait mince,
                    // puis large ET plus claire sous le pointeur. Trois retours du 2026-09-12
                    // l'ont fixée : d'abord « plus large, sans changer de couleur », puis le soir
                    // « retire l'élargissement ; pour dire qu'on peut agir dessus, la couleur des
                    // éléments survolés ; et un rail plus sombre que le fond », puis dans la nuit
                    // « la poignée de la couleur de la liste, et le rail qui la déborde d'un
                    // pixel de chaque côté, en butée aussi ». D'où : 8 px dans tous les états,
                    // poignée de la teinte de la liste au repos et des rangées survolées sous le
                    // pointeur, centrée sur un rail de 10 px et 1 px plus long à chaque bout.
                    // Posé dans le scope du panneau, comme `design::scroll_area` le fait pour les
                    // siens — sans son gabarit, qui est celui de la fenêtre Options du jeu, pas
                    // de ce panneau porté du web.
                    //
                    // **Le rail est peint ICI, pas par egui.** egui donne au rail exactement
                    // l'étendue de la poignée (même `cross`, même `scroll_bar_rect`) : il ne peut
                    // ni la déborder ni s'allonger d'un pixel en butée. Il est donc peint sous la
                    // `ScrollArea`, sur la colonne qu'elle réserve, et son propre fond est rendu
                    // transparent (opacités à zéro). Avec le peintre du PANNEAU, pas celui de la
                    // liste : celle-ci écrête à son rectangle, et le pixel qui dépasse à chaque
                    // bout y disparaissait (mesuré sur la capture : 175 rangées de rail pour 177
                    // attendues).
                    let inset = tokens::AUTOCOMPLETE_SCROLLBAR_TRACK_INSET;
                    let colonne = tokens::AUTOCOMPLETE_SCROLLBAR_WIDTH + 2.0 * inset;
                    let rail = egui::Rect::from_min_max(
                        egui::pos2(liste.right() - colonne, liste.top() - inset),
                        egui::pos2(liste.right(), liste.bottom() + inset),
                    );
                    ui.painter().rect_filled(
                        rail,
                        egui::CornerRadius::same(
                            tokens::AUTOCOMPLETE_SCROLLBAR_RADIUS + inset as u8,
                        ),
                        tokens::AUTOCOMPLETE_SCROLLBAR_TRACK,
                    );
                    let scroll = &mut contenu.style_mut().spacing.scroll;
                    scroll.floating = true;
                    scroll.floating_width = tokens::AUTOCOMPLETE_SCROLLBAR_WIDTH;
                    scroll.bar_width = tokens::AUTOCOMPLETE_SCROLLBAR_WIDTH;
                    // La barre a sa colonne — celle du rail : elle ne recouvre jamais la mention
                    // de droite. La marge extérieure la décolle du bord d'un pixel, ce qui la
                    // centre dans le rail.
                    scroll.floating_allocated_width = colonne;
                    scroll.bar_outer_margin = inset;
                    scroll.foreground_color = false;
                    scroll.handle_min_length = tokens::AUTOCOMPLETE_SCROLLBAR_MIN_HANDLE;
                    // Poignée pleine dans tous les états : c'est sa teinte qui dit le survol, pas
                    // une opacité ni une largeur. Le rail d'egui, lui, est invisible (voir plus
                    // haut).
                    scroll.dormant_background_opacity = 0.0;
                    scroll.active_background_opacity = 0.0;
                    scroll.interact_background_opacity = 0.0;
                    scroll.dormant_handle_opacity = 1.0;
                    scroll.active_handle_opacity = 1.0;
                    scroll.interact_handle_opacity = 1.0;
                    let visuals = contenu.visuals_mut();
                    let radius = egui::CornerRadius::same(tokens::AUTOCOMPLETE_SCROLLBAR_RADIUS);
                    for widget in [
                        &mut visuals.widgets.noninteractive,
                        &mut visuals.widgets.inactive,
                    ] {
                        widget.bg_fill = tokens::AUTOCOMPLETE_SCROLLBAR_THUMB;
                        widget.corner_radius = radius;
                    }
                    // `hovered` ne s'applique que le pointeur SUR la poignée (egui vérifie sa
                    // position, pas seulement le survol de la colonne) ; `active` pendant le
                    // glissement.
                    for widget in [&mut visuals.widgets.hovered, &mut visuals.widgets.active] {
                        widget.bg_fill = tokens::AUTOCOMPLETE_SCROLLBAR_THUMB_HOVERED;
                        widget.corner_radius = radius;
                    }
                    egui::ScrollArea::vertical()
                        .max_height(corps)
                        .auto_shrink([false; 2])
                        // Sans animation : une flèche ramène la rangée en vue à la frame même,
                        // comme `scrollIntoView` côté web — et un harnais offscreen n'a pas à
                        // attendre qu'un défilement converge.
                        .animated(false)
                        .show(&mut contenu, |ui| {
                            // La largeur DISPONIBLE, pas celle de la liste : la colonne de la
                            // barre en est retirée, et une rangée qui passerait dessous y
                            // perdrait sa mention.
                            let largeur = ui.available_width();
                            for (rang, &index) in visible.iter().enumerate() {
                                let row =
                                    self.paint_row(ui, index, rang, active, largeur, &mut outcome);
                                if suivre_au_clavier && rang == active {
                                    ui.scroll_to_rect(row, None);
                                }
                            }
                        });
                    // Pas de curseur particulier sur la barre : la main qui agrippe, demandée puis
                    // retirée dans la même nuit (2026-09-12), a vécu une version. C'est la teinte
                    // de la poignée sous le pointeur qui dit qu'on peut agir dessus.
                } else {
                    for (rang, &index) in visible.iter().enumerate() {
                        self.paint_row(
                            &mut contenu,
                            index,
                            rang,
                            active,
                            liste.width(),
                            &mut outcome,
                        );
                    }
                }
            });
        outcome
    }

    fn paint_filters(
        &self,
        ui: &Ui,
        base: egui::Id,
        rect: egui::Rect,
        actif: Option<u16>,
        name: &str,
    ) -> Option<Option<u16>> {
        let design = DesignSystem::get(ui.ctx());
        let mut clicked = None;
        for (i, filtre) in self.filters.iter().enumerate() {
            let cell = egui::Rect::from_min_size(
                egui::pos2(
                    rect.left()
                        + tokens::AUTOCOMPLETE_FILTER_BAR_PAD
                        + i as f32
                            * (tokens::AUTOCOMPLETE_FILTER_BUTTON
                                + tokens::AUTOCOMPLETE_FILTER_GAP),
                    rect.center().y - tokens::AUTOCOMPLETE_FILTER_BUTTON / 2.0,
                ),
                Vec2::splat(tokens::AUTOCOMPLETE_FILTER_BUTTON),
            );
            // La main, comme sur tout ce qui se clique — `cursor: pointer` du web.
            let response = ui
                .interact(
                    cell,
                    base.with(("ds-autocomplete-filter", i)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let est_actif = filtre.category == actif;
            if est_actif || response.hovered() {
                ui.painter().rect_filled(
                    cell,
                    tokens::AUTOCOMPLETE_FILTER_RADIUS,
                    tokens::SELECT_ROW_HIGHLIGHT,
                );
            }
            if est_actif {
                ui.painter().rect_stroke(
                    cell,
                    tokens::AUTOCOMPLETE_FILTER_RADIUS,
                    egui::Stroke::new(1.0, tokens::STEPPER_ICON_TINT),
                    egui::StrokeKind::Inside,
                );
            }
            if let Some(icon) = filtre.icon {
                let base = filtre.tint.unwrap_or(egui::Color32::WHITE);
                let teinte = if est_actif || response.hovered() {
                    filtre.tint_highlight.unwrap_or(base)
                } else {
                    base.gamma_multiply_u8(tokens::AUTOCOMPLETE_FILTER_IDLE_ALPHA)
                };
                let boite = cell.shrink(tokens::AUTOCOMPLETE_FILTER_ICON_PAD);
                let peint = fit::contain_rect(boite, icon.size);
                egui::Image::from_texture(SizedTexture::new(icon.id, peint.size()))
                    .uv(filtre.icon_uv)
                    .tint(teinte)
                    .paint_at(ui, peint);
            }
            crate::design::tooltip(&response).text(&filtre.tooltip);
            if response.clicked() {
                tracing::debug!(
                    component = "autocomplete",
                    name,
                    filtre = ?filtre.category,
                    "filtre cliqué"
                );
                clicked = Some(filtre.category);
            }
        }
        let _ = design;
        // Le filet qui sépare la bande des suggestions — le même jeton que la liste dépliée du jeu.
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            egui::Stroke::new(1.0, tokens::SELECT_LIST_TOP_LINE),
        );
        clicked
    }

    /// Peint une rangée et rend son rectangle — l'appelant s'en sert pour la ramener en vue.
    fn paint_row(
        &self,
        ui: &mut Ui,
        index: usize,
        rang: usize,
        active: usize,
        width: f32,
        outcome: &mut PanelOutcome,
    ) -> egui::Rect {
        let entry = &self.entries[index];
        let (row, response) = ui.allocate_exact_size(
            Vec2::new(width, tokens::AUTOCOMPLETE_ROW_HEIGHT),
            if entry.disabled {
                Sense::hover()
            } else {
                Sense::click()
            },
        );
        // La main sur ce qui se choisit, la flèche sur ce qui ne se choisit pas — `cursor:
        // pointer` de `.wakfu-autocomplete-item-main`, `cursor: default` de sa variante
        // `.disabled`.
        let response = if entry.disabled {
            response
        } else {
            response.on_hover_cursor(egui::CursorIcon::PointingHand)
        };

        // **Aucune surbrillance sur une entrée désactivée**, même survolée : une ligne grisée qui
        // s'allume promet un clic qui n'arrivera pas.
        let highlighted = !entry.disabled && (rang == active || response.hovered());
        if highlighted {
            ui.painter()
                .rect_filled(row, 0, tokens::SELECT_ROW_HIGHLIGHT);
        }
        // La teinte propre à l'entrée, foncée sur la rangée surlignée si l'appelant en fournit une.
        let tint = if highlighted {
            entry.tint_highlight.or(entry.tint)
        } else {
            entry.tint
        };
        if response.hovered() && !entry.disabled {
            outcome.hovered_row = Some(rang);
        }
        if response.clicked() {
            outcome.clicked_row = Some(index);
        }

        // La géométrie du web, cote pour cote — voir le schéma au-dessus de
        // `AUTOCOMPLETE_ROW_HEIGHT` dans `tokens.rs` : marge 10, gemme dans sa boîte de 14, puis
        // une colonne d'image de 30 qui commence à 30 du bord, puis 10 d'écart, puis le nom.
        let marge = row.left() + tokens::AUTOCOMPLETE_ROW_PADDING_X;
        if let Some(gem) = entry.gem {
            let boite = egui::Rect::from_center_size(
                egui::pos2(marge + tokens::AUTOCOMPLETE_GEM_BOX / 2.0, row.center().y),
                Vec2::splat(tokens::AUTOCOMPLETE_GEM_BOX),
            );
            // À son rapport NATIF, comme `object-fit: contain` : une gemme du jeu fait 13 × 20 et
            // entre dans la boîte en 9,1 × 14. La taille vient avec la texture depuis le
            // 2026-09-17 — elle était un champ à part, qu'un appelant pouvait oublier, et c'est
            // précisément ce que l'onglet Alertes montrait jusqu'au 2026-09-12 au soir (« très
            // fortement agrandies et aplaties »).
            let peint = fit::contain_rect(boite, gem.size);
            egui::Image::from_texture(SizedTexture::new(gem.id, peint.size())).paint_at(ui, peint);
        }
        // Sans colonne de gemme, l'image prend sa place, au bord de la marge.
        let decalage = if self.gem_column {
            tokens::AUTOCOMPLETE_IMAGE_COLUMN_OFFSET
        } else {
            0.0
        };
        let colonne = egui::Rect::from_min_size(
            egui::pos2(marge + decalage, row.top()),
            Vec2::new(tokens::AUTOCOMPLETE_IMAGE_COLUMN, row.height()),
        );
        if let Some(image) = entry.image {
            // Même règle que la gemme : la boîte est carrée, l'image y est inscrite à son rapport.
            // Un monstre servi par `wakassets/monsterIllustrations` est une bannière, pas un carré.
            let boite = egui::Rect::from_center_size(
                colonne.center(),
                Vec2::splat(tokens::AUTOCOMPLETE_IMAGE_SIZE),
            );
            let peint = fit::contain_rect(boite, image.size);
            // Jamais teintée : une illustration en couleurs multipliée par la teinte du libellé
            // devient une silhouette (retour utilisateur du 2026-11-30).
            egui::Image::from_texture(SizedTexture::new(image.id, peint.size()))
                .paint_at(ui, peint);
        }
        let x = colonne.right() + tokens::AUTOCOMPLETE_ROW_GAP;

        let couleur = if entry.disabled {
            tokens::TEXT_DISABLED
        } else {
            tint.unwrap_or(tokens::SELECT_TEXT)
        };
        // Le texte secondaire d'abord : c'est lui qui dit où le libellé doit s'arrêter.
        let mut label_right = row.right();
        if let (false, None, Some(detail)) = (entry.disabled, entry.action, entry.detail.as_ref()) {
            let right = row.right() - tokens::AUTOCOMPLETE_MENTION_MARGIN;
            let max_width = (row.width() / 2.0).max(40.0);
            let font = text::label_font(ui.ctx(), tokens::AUTOCOMPLETE_MENTION_FONT_SIZE);
            // Sur la surbrillance dorée, le gris des mentions ne se lit plus : la couleur du
            // libellé, atténuée.
            let detail_color = if highlighted {
                tokens::SELECT_TEXT.gamma_multiply(0.75)
            } else {
                tokens::TEXT_DISABLED
            };
            let mut job =
                egui::text::LayoutJob::simple_singleline(detail.clone(), font, detail_color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(max_width);
            let galley = ui.painter().layout_job(job);
            let left = right - galley.size().x;
            ui.painter().galley(
                egui::pos2(left, row.center().y - galley.size().y / 2.0),
                galley,
                detail_color,
            );
            label_right = left - tokens::AUTOCOMPLETE_ROW_GAP;
        }
        // Écrêté à la rangée : un nom long ne déborde pas sur le panneau voisin, où il passerait
        // pour un bug de mise en page.
        let label_clip = egui::Rect::from_min_max(row.min, egui::pos2(label_right, row.max.y));
        ui.painter()
            .with_clip_rect(label_clip.intersect(ui.clip_rect()))
            .text(
                egui::pos2(x, row.center().y),
                Align2::LEFT_CENTER,
                &entry.label,
                text::label_font(ui.ctx(), tokens::AUTOCOMPLETE_ENTRY_FONT_SIZE),
                couleur,
            );

        // **L'action de la rangée**, tout à droite — une entrée désactivée n'en a pas : elle est
        // déjà suivie, il n'y a plus rien à en faire.
        if let (false, Some(icone)) = (entry.disabled, entry.action) {
            let boite = egui::Rect::from_center_size(
                egui::pos2(
                    row.right()
                        - tokens::AUTOCOMPLETE_ROW_PADDING_X
                        - tokens::AUTOCOMPLETE_ACTION_BOX / 2.0,
                    row.center().y,
                ),
                Vec2::splat(tokens::AUTOCOMPLETE_ACTION_BOX),
            );
            let zone = ui
                .interact(boite, response.id.with("action"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let ds = DesignSystem::get(ui.ctx());
            ds.paint_icon(
                ui.painter(),
                egui::Rect::from_center_size(
                    boite.center(),
                    glyph_fit(
                        ds.icon_native_size(icone),
                        tokens::AUTOCOMPLETE_ACTION_GLYPH,
                    ),
                ),
                icone,
                if zone.hovered() {
                    tokens::AUTOCOMPLETE_ACTION_HOVERED
                } else {
                    tokens::AUTOCOMPLETE_ACTION_IDLE
                },
            );
            // Le composant du design system, comme les boutons de filtre de ce même panneau.
            // Un passage précédent avait gardé `on_hover_text` ici, croyant le composant incapable
            // de sortir au-dessus du panneau flottant ; c'était une lecture de planche, pas un
            // fait : les deux passent par le MÊME `egui::Tooltip::for_enabled` (voir
            // `Response::on_hover_ui`), seul l'alignement change — et c'est le repli `TOP` qui
            // envoyait le texte hors du cadre capturé.
            if let Some(texte) = entry.action_tooltip.as_ref() {
                crate::design::tooltip(&zone).text(texte);
            }
            if zone.clicked() {
                outcome.clicked_action = Some(index);
            }
            // L'action mange le survol de la rangée : sans ça, pointer le glyphe rendrait aussi
            // l'entrée « active » au clavier, et la flèche du bas repartirait d'ailleurs.
            if zone.hovered() {
                outcome.hovered_row = None;
            }
        }

        if let (true, Some(mention)) = (entry.disabled, entry.mention.as_ref()) {
            ui.painter().text(
                egui::pos2(
                    row.right() - tokens::AUTOCOMPLETE_MENTION_MARGIN,
                    row.center().y,
                ),
                Align2::RIGHT_CENTER,
                mention,
                text::label_font(ui.ctx(), tokens::AUTOCOMPLETE_MENTION_FONT_SIZE),
                tokens::TEXT_DISABLED,
            );
        }
        row
    }
}

struct PanelOutcome {
    /// Le rectangle réellement peint — mémorisé par [`Autocomplete::show`] pour que le panneau
    /// survive à la frame d'appui d'un clic (voir la doc de la condition d'ouverture).
    panel_rect: egui::Rect,
    clicked_filter: Option<Option<u16>>,
    hovered_row: Option<usize>,
    clicked_row: Option<usize>,
    clicked_action: Option<usize>,
}

/// La flèche pressée, consommée pour que le champ de saisie ne la reçoive pas.
fn fleche(ui: &Ui) -> Option<isize> {
    ui.input_mut(|i| {
        if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
            Some(1)
        } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
            Some(-1)
        } else {
            None
        }
    })
}

/// L'entrée active après un déplacement de `delta` — **en sautant les désactivées, et en bouclant**.
///
/// La boucle s'arrête au bout d'un tour complet : si TOUTES les entrées visibles sont désactivées,
/// elle rend l'indice de départ plutôt que de tourner indéfiniment. Ce cas n'est pas théorique —
/// chercher un objet déjà entièrement suivi le produit.
fn suivante(
    visible: &[usize],
    entries: &[AutocompleteEntry],
    depuis: usize,
    delta: isize,
) -> usize {
    if visible.is_empty() {
        return 0;
    }
    let len = visible.len() as isize;
    let mut index = depuis as isize;
    for _ in 0..visible.len() {
        index = (index + delta).rem_euclid(len);
        if !entries[visible[index as usize]].disabled {
            break;
        }
    }
    index as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entrees(desactivees: &[bool]) -> Vec<AutocompleteEntry> {
        desactivees
            .iter()
            .enumerate()
            .map(|(i, &off)| {
                let mut entry = AutocompleteEntry::new(format!("entrée {i}"), 0);
                entry.disabled = off;
                entry
            })
            .collect()
    }

    #[test]
    fn la_navigation_saute_les_entrees_desactivees() {
        let entries = entrees(&[false, true, false]);
        let visible = vec![0, 1, 2];
        // Depuis la première, ↓ saute la deuxième (désactivée) et atteint la troisième.
        assert_eq!(suivante(&visible, &entries, 0, 1), 2);
        // Et en remontant, symétriquement.
        assert_eq!(suivante(&visible, &entries, 2, -1), 0);
    }

    #[test]
    fn la_navigation_boucle() {
        let entries = entrees(&[false, false]);
        let visible = vec![0, 1];
        assert_eq!(suivante(&visible, &entries, 1, 1), 0, "depuis la dernière");
        assert_eq!(suivante(&visible, &entries, 0, -1), 1, "depuis la première");
    }

    /// Le cas qui ferait tourner une boucle naïve indéfiniment : chercher un objet dont TOUTES les
    /// suggestions sont déjà suivies.
    #[test]
    fn toutes_desactivees_ne_boucle_pas_indefiniment() {
        let entries = entrees(&[true, true, true]);
        let visible = vec![0, 1, 2];
        assert_eq!(suivante(&visible, &entries, 0, 1), 0);
    }

    #[test]
    fn liste_vide_reste_a_zero() {
        assert_eq!(suivante(&[], &entrees(&[]), 0, 1), 0);
    }

    #[test]
    fn le_filtre_restreint_aux_entrees_de_sa_categorie() {
        let mut query = String::new();
        let entries = vec![
            AutocompleteEntry::new("équipement", 1),
            AutocompleteEntry::new("ressource", 2),
            AutocompleteEntry::new("autre équipement", 1),
        ];
        let composant = autocomplete(&mut query).entries(&entries);
        assert_eq!(composant.visible(None), vec![0, 1, 2], "« Tout »");
        assert_eq!(composant.visible(Some(1)), vec![0, 2]);
        assert_eq!(composant.visible(Some(2)), vec![1]);
        assert!(composant.visible(Some(9)).is_empty(), "catégorie absente");
    }
}
