//! Catalogue objets/monstres (lot L3, §7.4 du plan) — miroir réduit de `CatalogService.
//! findWakfuItemEntry`/`findWakfuMonsterEntry` (`catalog.service.ts`). Né du STRICT nécessaire
//! pour résoudre une icône réelle d'objet/monstre suivi dans le panneau Suivi (retour utilisateur
//! 2026-09-02 : « comme les images de ressources/monstres n'est pas présent c'est très compliqué
//! pour l'utilisateur » de distinguer les tuiles entre elles avec la même icône générique
//! partout), étendu depuis à la résolution de la recette (`find_item_has_recipe`, [`CatalogIndex::
//! recipe`]) et du classement boss/archimonstre/dominant d'un monstre (`find_monster_classification`,
//! voir `MonsterClassification`) — la résolution des DONJONS et des FAMILLES DE MONSTRES vit dans
//! `dungeon.rs`/`monster_family.rs`.
//!
//! **Référentiel embarqué, français seul (2026-11-27, `docs/plan-historique-local.md` §4)** : le
//! catalogue ne vient plus de `GET /api/v1/catalog/` mais de `assets/referentiel.json`, généré par
//! `tools/referentiel` depuis les JSON du dépôt web, avec les mêmes règles que l'index compact du
//! serveur (voir [`crate::referentiel`]). Les noms en/es/pt ont disparu : le parseur ne lit que des
//! logs en français.
//!
//! Pas d'IO ici : `CatalogIndex::from_json` prend un `serde_json::Value` déjà lu.

use std::collections::HashMap;

use crate::roster::normalize_wakfu_name;

/// D'où vient l'icône — détermine le sous-dossier `wakassets` (voir `IconRef::image_path`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKind {
    Item,
    Monster,
    /// Gemme de rareté (`wakassets/rarities/{n}.png`) — le pictogramme qui précède le nom d'un
    /// objet dans le panneau de suggestions, miroir de `wakfuRarityIconUrl`
    /// (`wakfu-item-rarity.data.ts`).
    ///
    /// Ce n'est **pas** un asset du design system mais une image distante, du même CDN et du même
    /// genre que les icônes d'objets : elle passe donc par le même `RemoteIconStore`, sans rien
    /// d'embarqué. Le `gfx_id` porte ici le **numéro d'icône** de la rareté — voir
    /// [`rarity_icon_number`], et surtout sa mise en garde.
    Rarity,
    /// Icône de catégorie (`wakassets/itemTypes/{n}.png`) — les pictogrammes de la bande de
    /// filtres en tête de l'autocomplétion, miroir de `wakfuItemCategoryIconUrl`
    /// (`wakfu-item-category.data.ts`).
    ///
    /// Même nature que [`IconKind::Rarity`] : une image distante, pas un asset embarqué. Le nom du
    /// sous-dossier (`itemTypes`) est celui d'Ankama ; le web, lui, parle de « catégorie » partout
    /// — d'où le nom de la variante, qui suit le vocabulaire du produit plutôt que celui du CDN.
    ///
    /// Le `gfx_id` porte le numéro d'icône : celui d'une catégorie ([`WakfuItemCategory::
    /// icon_number`]), ou l'un des deux numéros à part que le filtre utilise sans qu'ils soient des
    /// catégories — voir [`IconRef::for_all_categories`] et [`IconRef::for_monster_category`].
    ItemCategory,
    /// Icône de sort (`wakassets/spells/{n}.png`) — le bloc « ligne de sorts » du panneau Combat
    /// (`overlay-ui::panels::combat_spell_block`), résolue par `crate::spells::SpellIndex` depuis
    /// le référentiel embarqué `assets/spells.json`. Même nature que les autres variantes : une
    /// image distante, téléchargée et mise en cache par le même `RemoteIconStore`. Le `gfx_id`
    /// est le numéro de fichier du chemin `picture` du référentiel.
    Spell,
    /// Icône de bonus PA/PM (`wakassets/timePointBonus/{n}.png`) — les « 1 PM », « 10 PA »… que
    /// `assets/monster-spells.json` range parmi les sorts des monstres depuis le référentiel
    /// enrichi du 2026-09-21. Même circuit que [`IconKind::Spell`] ; seul le sous-dossier du CDN
    /// change, et c'est le dossier du chemin `picture` qui choisit entre les deux
    /// (`crate::spells::picture_icon`).
    TimePointBonus,
    /// Vignette d'une famille de monstres (`wakassets/monstersfamily/{n}.png`) — le champ
    /// `picture` de la section `monsterFamilies` du référentiel, l'image d'un groupe « famille »
    /// de la fenêtre d'historique (`typeGroupImageUrl` du site). Même circuit que les autres.
    MonsterFamily,
    /// Illustration d'un donjon (`wakassets/bossIllustrations/{n}.png`, paysage ~2:1) — le champ
    /// `picture` de la section `dungeons`, l'image d'un groupe ou d'un run de donjon
    /// (`dungeonGroupImageUrl` du site).
    BossIllustration,
    /// Icône d'une quête ou d'un exploit (`wakassets/achievements/{n}.png`) — le numéro d'icône
    /// de `assets/quests.json` (`crate::quests`). Même circuit que les autres variantes.
    Achievement,
    /// Icône d'un état (`wakassets/states/{n}.png`, sinon `cdn/states/` de l'overlay) — la
    /// tuile d'un état, d'un effet nommé ou d'un passif que le log de combat nomme comme un sort
    /// (« Enflammé », « Technique Suprême du Lardoss »), résolue par `crate::spells::EffectIndex`
    /// depuis `assets/effects.json`. Même circuit que [`IconKind::Spell`].
    State,
}

/// Référence suffisante pour construire le chemin de l'icône réelle — voir `image_path`. `gfx_id` est
/// toujours une chaîne ici même pour un objet (dont le `gfxId` catalogue est numérique) : la seule
/// utilisation qu'on en fait est une interpolation dans une URL, pas de calcul dessus.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IconRef {
    pub kind: IconKind,
    pub gfx_id: String,
}

impl IconRef {
    /// Sous-dossier `wakassets` de la **première** source d'une icône — voir [`Self::image_paths`].
    fn primary_folder(&self) -> &'static str {
        match self.kind {
            IconKind::Item => "items",
            IconKind::Monster => "monsters",
            IconKind::Rarity => "rarities",
            IconKind::ItemCategory => "itemTypes",
            IconKind::Spell => "spells",
            IconKind::TimePointBonus => "timePointBonus",
            IconKind::MonsterFamily => "monstersfamily",
            IconKind::BossIllustration => "bossIllustrations",
            IconKind::Achievement => "achievements",
            IconKind::State => "states",
        }
    }

    /// Le chemin de la source principale de l'icône, relatif à l'origine des icônes
    /// (`items/1234.png`) — le premier élément de [`Self::image_paths`], seul chemin à essayer
    /// pour tout ce qui n'est pas un monstre. C'est le chemin **`wakassets`**, repris à
    /// l'identique par le CDN de l'overlay pour les images qui y manquent (voir
    /// `overlay_sync::client::icon_urls` — depuis le 2026-11-27, plus de relais par l'API du site,
    /// `docs/plan-historique-local.md` §5). Sert aussi de nom lisible dans le journal et les tests.
    pub fn image_path(&self) -> String {
        format!("{}/{}.png", self.primary_folder(), self.gfx_id)
    }

    /// Miroir exact d'`itemImageCandidates`/`monsterImageCandidates` (`item-icon.component.ts`,
    /// `entity-icon.component.ts`) — CDN communautaire `wakassets`, seule source retenue par le
    /// web pour ce niveau de détail (pas de repli officiel Ankama, `pictureUrl` volontairement
    /// exclu de l'index compact, voir sa doc côté serveur). **Dans l'ordre où les essayer** : la
    /// première qui répond gagne, comme la cascade `(error)` de l'`<img>` côté web.
    ///
    /// Un monstre a **deux** sources : `monsters/{gfxId}.png` (icône carrée standard) puis
    /// `monsterIllustrations/{gfxId}.png` — `wakassets` répartit les monstres entre ces deux
    /// dossiers, jamais le même `gfxId` dans les deux, et certains boss n'existent que dans le
    /// second (vécu 2026-09-16 sur un fichier utilisateur : « Troolk Hoogan », « The
    /// Undertroolker », « Rey Mystroolrio » sans image dans l'overlay alors que le site les
    /// affichait — 34 des 61 monstres du référentiel d'origine étaient dans ce cas, voir le
    /// `CLAUDE.md` de `wakfu-companion`). Les autres genres n'ont qu'une source.
    pub fn image_paths(&self) -> Vec<String> {
        let mut paths = vec![self.image_path()];
        if self.kind == IconKind::Monster {
            paths.push(format!("monsterIllustrations/{}.png", self.gfx_id));
        }
        paths
    }

    /// La gemme d'une rareté — `wakassets/rarities/{n}.png`, comme `wakfuRarityIconUrl` côté web.
    ///
    /// Rien à résoudre dans le catalogue : la rareté suffit, contrairement à l'icône d'un objet
    /// qui a besoin de son `gfxId`. D'où un constructeur plutôt qu'une méthode de `CatalogIndex`.
    pub fn for_rarity(rarity: WakfuRarity) -> Self {
        Self {
            kind: IconKind::Rarity,
            gfx_id: rarity_icon_number(rarity).to_string(),
        }
    }

    /// L'icône d'une catégorie d'objet — `wakassets/itemTypes/{n}.png`, comme
    /// `wakfuItemCategoryIconUrl` côté web.
    pub fn for_item_category(category: WakfuItemCategory) -> Self {
        Self {
            kind: IconKind::ItemCategory,
            gfx_id: category.icon_number().to_string(),
        }
    }

    /// L'icône du bouton « Tout » de la bande de filtres — miroir de
    /// `WAKFU_ALL_CATEGORY_ICON_URL`.
    ///
    /// **Ce n'est pas une catégorie** : c'est la remise à zéro du filtre, d'où un constructeur à
    /// part plutôt qu'une variante de plus dans [`WakfuItemCategory`]. Son numéro est `-1`, qui
    /// n'appartient à aucun objet.
    pub fn for_all_categories() -> Self {
        Self {
            kind: IconKind::ItemCategory,
            gfx_id: "-1".to_string(),
        }
    }

    /// L'icône du filtre « Monstres » — miroir de `WAKFU_MONSTER_CATEGORY_ICON_URL`.
    ///
    /// **Pas une catégorie d'objet non plus** : le web filtre par `kind === 'enemy'`, pas par la
    /// catégorie d'un objet, et ce filtre n'existe que dans le domaine qui mélange les deux.
    pub fn for_monster_category() -> Self {
        Self {
            kind: IconKind::ItemCategory,
            gfx_id: "282".to_string(),
        }
    }
}

/// Catégorie large d'un objet — miroir de `WakfuItemCategory` (`wakfu-item-category.data.ts`).
///
/// **L'ordre de déclaration est celui de `WAKFU_ITEM_CATEGORIES`**, donc celui dans lequel le web
/// range les boutons de sa bande de filtres. Il coïncide avec `ITEM_CATEGORY_SORT_ORDER`, l'entier
/// par lequel l'index compact encode la catégorie d'un objet (`categorySortOrder`, 9ᵉ champ de
/// [`RawItemRow`]).
///
/// Aucune variante « Monstres » : un monstre n'est pas un objet — le web filtre dessus par `kind`,
/// pas par catégorie (voir [`IconRef::for_monster_category`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WakfuItemCategory {
    Equipment,
    Resources,
    Sublimations,
    Harvests,
    HavenBag,
    Cosmetics,
    Craft,
    Misc,
}

impl WakfuItemCategory {
    /// La catégorie encodée par l'index compact — miroir d'`ITEM_CATEGORY_SORT_ORDER`
    /// (`wakfu-item-category.data.ts`), qui est l'ordre de déclaration de cette énumération.
    ///
    /// Repli sur `Misc` pour tout ordre inconnu, comme le web retombe sur `"misc"` : une catégorie
    /// ajoutée côté serveur avant ce module ne doit pas faire disparaître l'objet du référentiel,
    /// juste le ranger dans « Divers ».
    ///
    /// **À ne pas confondre avec [`WakfuItemCategory::icon_number`]** : l'ordre de tri sert à
    /// l'encodage, le numéro d'icône vient de l'encyclopédie. Les deux n'ont aucun rapport — voir
    /// le test `ordre_de_tri_et_numero_dicone_sont_deux_tables_distinctes`.
    fn from_sort_order(order: i64) -> Self {
        match order {
            1 => WakfuItemCategory::Resources,
            2 => WakfuItemCategory::Sublimations,
            3 => WakfuItemCategory::Harvests,
            4 => WakfuItemCategory::HavenBag,
            5 => WakfuItemCategory::Cosmetics,
            6 => WakfuItemCategory::Craft,
            0 => WakfuItemCategory::Equipment,
            _ => WakfuItemCategory::Misc, // 7 (Misc lui-même) ET tout ordre non reconnu.
        }
    }

    /// Numéro d'icône `itemTypes` — miroir d'`ITEM_CATEGORY_ICON_NUMBER`. Ce sont les ids de
    /// l'arbre de filtre « Types » de l'encyclopédie officielle, sans rapport avec l'ordre de tri :
    /// ne pas les dériver de la position dans l'énumération.
    pub fn icon_number(self) -> i32 {
        match self {
            WakfuItemCategory::Equipment => 109,
            WakfuItemCategory::Resources => 226,
            WakfuItemCategory::Sublimations => 602,
            WakfuItemCategory::Harvests => 237,
            WakfuItemCategory::HavenBag => 295,
            WakfuItemCategory::Cosmetics => 525,
            WakfuItemCategory::Craft => 761,
            WakfuItemCategory::Misc => 385,
        }
    }
}

/// Numéro d'icône de rareté Ankama — miroir de `RARITY_ICON_NUMBER` (`wakfu-item-rarity.data.ts`),
/// c'est-à-dire la rareté numérique BRUTE d'Ankama (`definition.rarity` des gamedata).
///
/// **À ne pas confondre avec l'ordre de tri** ([`rarity_from_sort_order`]) : les deux tables
/// coïncident jusqu'à `Legendary` puis divergent — le tri classe souvenir 5, épique 6, relique 7,
/// alors que le jeu numérote relique 5, souvenir 6, épique 7. Prendre l'une pour l'autre affiche
/// la gemme d'une autre rareté pour ces trois-là, sans rien casser par ailleurs : exactement le
/// genre d'écart qu'on ne voit pas à la relecture, d'où le test `les_deux_tables_de_rarete_
/// divergent_bien`.
fn rarity_icon_number(rarity: WakfuRarity) -> u8 {
    match rarity {
        WakfuRarity::Old => 0,
        WakfuRarity::Common => 1,
        WakfuRarity::Rare => 2,
        WakfuRarity::Mythical => 3,
        WakfuRarity::Legendary => 4,
        WakfuRarity::Relic => 5,
        WakfuRarity::Memory => 6,
        WakfuRarity::Epic => 7,
    }
}

/// Rareté d'objet — miroir de `WakfuRarity` (`wakfu-item-rarity.data.ts`). `Old` (« Ancien »,
/// objets historiques retirés du jeu) n'est en pratique jamais renvoyée au runtime côté web (les
/// objets `old` sont exclus de ce qui est exposé par le catalogue serveur) ; conservée ici
/// uniquement pour que `rarity_from_sort_order` couvre bien les 8 valeurs de `RARITY_SORT_ORDER`
/// sans repli arbitraire sur une valeur voisine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakfuRarity {
    Old,
    Common,
    Rare,
    Mythical,
    Legendary,
    Memory,
    Epic,
    Relic,
}

/// Miroir de `RARITY_SORT_ORDER` (`wakfu-item-rarity.data.ts`) — l'index compact
/// (`server/catalog/compact-index.ts`) encode la rareté par cet entier, pas par son nom. Toute
/// valeur inconnue (référentiel étendu côté serveur avant ce module) retombe sur `Common`, comme
/// `getWakfuItemRarity` (`?? 'common'`) pour un objet non résolu.
fn rarity_from_sort_order(order: i64) -> WakfuRarity {
    match order {
        0 => WakfuRarity::Old,
        2 => WakfuRarity::Rare,
        3 => WakfuRarity::Mythical,
        4 => WakfuRarity::Legendary,
        5 => WakfuRarity::Memory,
        6 => WakfuRarity::Epic,
        7 => WakfuRarity::Relic,
        _ => WakfuRarity::Common, // 1 (Common lui-même) ET tout ordre non reconnu.
    }
}

/// Lit un tuple positionnel d'objet — `[id, fr, gfxId, raritySortOrder, hasRecipe(0|1),
/// categorySortOrder]` (format écrit par `tools/referentiel`, voir sa doc). `None` pour une ligne
/// mal formée, ignorée plutôt que de faire échouer tout le chargement.
fn parse_item_row(row: &serde_json::Value) -> Option<(i64, String, String, i64, i64, i64)> {
    let row = row.as_array()?;
    Some((
        row.first()?.as_i64()?,
        row.get(1)?.as_str()?.to_string(),
        gfx_text(row.get(2)?)?,
        row.get(3)?.as_i64()?,
        row.get(4)?.as_i64()?,
        row.get(5)?.as_i64()?,
    ))
}

/// Un monstre lu dans le référentiel — voir [`parse_monster_row`].
struct MonsterRow {
    id: i64,
    name: String,
    gfx_id: String,
    family: i64,
    is_boss: bool,
    is_archi: bool,
    is_dominant: bool,
}

/// Lit un tuple positionnel de monstre — `[id, fr, gfxId, family(-1 si aucune), isBoss(0|1),
/// isArchi(0|1), isDominant(0|1)]`.
fn parse_monster_row(row: &serde_json::Value) -> Option<MonsterRow> {
    let row = row.as_array()?;
    Some(MonsterRow {
        id: row.first()?.as_i64()?,
        name: row.get(1)?.as_str()?.to_string(),
        gfx_id: gfx_text(row.get(2)?)?,
        family: row.get(3)?.as_i64()?,
        is_boss: row.get(4)?.as_i64()? != 0,
        is_archi: row.get(5)?.as_i64()? != 0,
        is_dominant: row.get(6)?.as_i64()? != 0,
    })
}

/// Un `gfxId` est numérique pour un objet, textuel pour un monstre : les deux se lisent, seule la
/// forme texte sert (interpolée dans une URL).
fn gfx_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Classement d'un monstre au sein de son combat — miroir (partiel) de la priorité utilisée par
/// `resolveFightTypeClassification` (`fight-image.util.ts`) : `boss > archimonstre > dominant`.
/// Le 4ᵉ palier web (« plus gros dégât ») n'a pas d'équivalent ici — c'est une donnée de combat en
/// cours, pas une propriété statique du référentiel, donc hors du périmètre de `CatalogIndex` ; un
/// futur consommateur (panneau Combat conscient du donjon, pas encore construit — voir §9 du plan,
/// PAS encore dans la liste des panneaux) l'ajoutera lui-même par-dessus ce classement de base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MonsterClassification {
    // Ordre de variantes délibéré : `Ord` dérivé croît dans le MÊME ordre de priorité que
    // `resolveFightTypeClassification` (`None` le plus faible, `Boss` le plus fort) — un
    // `.max()` entre plusieurs monstres d'un même combat donne directement la bonne réponse,
    // sans réécrire la comparaison à la main côté appelant.
    None,
    Dominant,
    Archi,
    Boss,
}

#[derive(Clone)]
struct ItemEntry {
    id: i64,
    /// Nom fr, tel qu'il s'écrit — celui d'un ingrédient de recette (voir [`CatalogIndex::recipe`]).
    name: String,
    icon: IconRef,
    rarity: WakfuRarity,
    has_recipe: bool,
    category: WakfuItemCategory,
}

#[derive(Clone)]
struct MonsterEntry {
    id: i64,
    icon: IconRef,
    family_id: Option<i64>,
    is_boss: bool,
    is_archi: bool,
    is_dominant: bool,
}

impl MonsterEntry {
    fn classification(&self) -> MonsterClassification {
        if self.is_boss {
            MonsterClassification::Boss
        } else if self.is_archi {
            MonsterClassification::Archi
        } else if self.is_dominant {
            MonsterClassification::Dominant
        } else {
            MonsterClassification::None
        }
    }
}

/// Index en RAM, construit une seule fois — O(1) par nom normalisé ET par id, jamais un balayage
/// linéaire (voir la mise en garde de §7.4 du plan : « le piège vécu côté web, ~10 s de gel, n'est
/// pas une bonne intention à éviter, c'est un test de non-régression »).
#[derive(Default)]
pub struct CatalogIndex {
    items_by_id: HashMap<i64, ItemEntry>,
    /// Par nom fr normalisé — deux objets homonymes : le premier (id le plus bas) gagne, cas
    /// limite déjà accepté tel quel côté web (`findWakfuItemEntry`, « renvoie une seule entrée
    /// arbitrairement »).
    items_by_name: HashMap<String, ItemEntry>,
    monsters_by_id: HashMap<i64, MonsterEntry>,
    /// Même règle qu'`items_by_name` ci-dessus.
    monsters_by_name: HashMap<String, MonsterEntry>,
    /// **Les objets dans l'ordre où ils se cherchent**, pour [`CatalogIndex::search_items`].
    ///
    /// Les deux `HashMap` ci-dessus ne peuvent pas servir : leur clé est normalisée (sans accent
    /// ni majuscule) et ne garde qu'un objet par nom. Un champ d'autocomplétion a besoin du nom tel
    /// qu'il s'écrit.
    ///
    /// Trié une fois à la construction, par nom : la recherche parcourt dans l'ordre et sort dès
    /// qu'elle a sa limite — le tri n'est pas refait à chaque frappe.
    searchable_items: Vec<SearchableItem>,
    /// **Les monstres dans l'ordre où ils se cherchent**, pour [`CatalogIndex::search_monsters`] —
    /// pendant exact de [`CatalogIndex::searchable_items`], et pour les mêmes raisons.
    ///
    /// Écrit pour le champ d'ajout de l'onglet « Suivi », qui cherche « objets ET monstres » là où
    /// celui des alertes ne cherchait que des objets (`domain="both"` contre `domain="item"` côté
    /// web).
    searchable_monsters: Vec<SearchableItem>,
    /// Ingrédients de chaque objet craftable — `(id de l'ingrédient, quantité)`, dans l'ordre du
    /// référentiel. Remplace `GET /api/v1/items/{id}` (voir `recipe.rs`).
    recipes: HashMap<i64, Vec<(i64, i64)>>,
    /// **Les objets homonymes**, par nom fr normalisé : seulement les noms portés par plusieurs
    /// objets (raretés différentes, ou objets distincts du même nom — « Larme d'Ogrest »), ids
    /// croissants. Sert la correction manuelle d'un objet dans l'historique
    /// ([`CatalogIndex::item_homonyms`]) : la résolution par nom seul ne sait pas les départager.
    item_homonyms: HashMap<String, Vec<i64>>,
}

/// Un objet tel que le champ d'ajout d'alerte le cherche — voir
/// [`CatalogIndex::searchable_items`].
#[derive(Clone)]
struct SearchableItem {
    id: i64,
    /// Le nom **fr**, tel qu'il s'écrit. C'est aussi le nom que le log emploie et donc celui qu'il
    /// faut stocker : les alertes se déclenchent sur la ligne « Vous avez ramassé … ».
    name: String,
    normalized: String,
}

/// Une suggestion rendue par [`CatalogIndex::search_items`].
#[derive(Debug, Clone, PartialEq)]
pub struct ItemSuggestion {
    pub id: i64,
    /// Nom fr, tel qu'il s'écrit — c'est ce qu'il faut stocker dans une alerte.
    pub name: String,
    pub rarity: WakfuRarity,
    pub category: WakfuItemCategory,
    pub icon: IconRef,
}

/// Une suggestion de MONSTRE rendue par [`CatalogIndex::search_monsters`].
///
/// **Pas de rareté ni de catégorie**, contrairement à [`ItemSuggestion`] : un monstre n'a ni l'une
/// ni l'autre. Le champ d'ajout du Suivi ne lui pose donc pas de gemme, et le range sous le seul
/// filtre « Monstres » ([`IconRef::for_monster_category`]).
#[derive(Debug, Clone, PartialEq)]
pub struct MonsterSuggestion {
    pub id: i64,
    /// Nom fr, tel qu'il s'écrit — c'est aussi celui que le log emploie, donc celui qu'il faut
    /// stocker dans une entrée de suivi.
    pub name: String,
    pub icon: IconRef,
    pub classification: MonsterClassification,
}

impl CatalogIndex {
    /// Construit l'index depuis `{ items: [...], monsters: [...], recipes: [...] }` — le
    /// référentiel embarqué (voir [`crate::referentiel`]), ou un extrait dans les tests. Une ligne
    /// mal formée est silencieusement ignorée plutôt que de faire échouer tout le chargement — un
    /// catalogue partiel (repli sur l'icône générique pour les entrées manquantes) reste
    /// préférable à aucun catalogue du tout.
    pub fn from_json(data: &serde_json::Value) -> Self {
        let mut index = Self::default();
        let rows = |key: &str| {
            data.get(key)
                .and_then(serde_json::Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default()
        };

        for (id, name, gfx_id, rarity_sort_order, has_recipe, category_sort_order) in
            rows("items").iter().filter_map(parse_item_row)
        {
            let entry = ItemEntry {
                id,
                name: name.clone(),
                icon: IconRef {
                    kind: IconKind::Item,
                    gfx_id,
                },
                rarity: rarity_from_sort_order(rarity_sort_order),
                has_recipe: has_recipe != 0,
                category: WakfuItemCategory::from_sort_order(category_sort_order),
            };
            let normalized = normalize_wakfu_name(&name);
            index
                .items_by_name
                .entry(normalized.clone())
                .or_insert_with(|| entry.clone());
            index.searchable_items.push(SearchableItem {
                id,
                normalized,
                name,
            });
            index.items_by_id.insert(id, entry);
        }
        // Tri une fois pour toutes — la recherche n'a plus qu'à parcourir. `sort_unstable_by` sur
        // le nom NORMALISÉ et non sur le nom brut : sans ça « Épée » tomberait après « Zorbak »,
        // les majuscules et les accents ne se comparant pas comme leur lettre de base en ordre
        // d'octets.
        index
            .searchable_items
            .sort_unstable_by(|a, b| a.normalized.cmp(&b.normalized));
        for group in index
            .searchable_items
            .chunk_by(|a, b| a.normalized == b.normalized)
            .filter(|group| group.len() > 1)
        {
            let mut ids: Vec<i64> = group.iter().map(|item| item.id).collect();
            ids.sort_unstable();
            index.item_homonyms.insert(group[0].normalized.clone(), ids);
        }

        for row in rows("monsters").iter().filter_map(parse_monster_row) {
            let entry = MonsterEntry {
                id: row.id,
                icon: IconRef {
                    kind: IconKind::Monster,
                    gfx_id: row.gfx_id,
                },
                family_id: (row.family != -1).then_some(row.family),
                is_boss: row.is_boss,
                is_archi: row.is_archi,
                is_dominant: row.is_dominant,
            };
            let normalized = normalize_wakfu_name(&row.name);
            index
                .monsters_by_name
                .entry(normalized.clone())
                .or_insert_with(|| entry.clone());
            index.searchable_monsters.push(SearchableItem {
                id: row.id,
                normalized,
                name: row.name,
            });
            index.monsters_by_id.insert(row.id, entry);
        }
        index
            .searchable_monsters
            .sort_unstable_by(|a, b| a.normalized.cmp(&b.normalized));

        // `[itemId, [[ingredientId, quantité], …]]`.
        for row in rows("recipes") {
            let Some((id, ingredients)) = row
                .as_array()
                .and_then(|row| Some((row.first()?.as_i64()?, row.get(1)?.as_array()?)))
            else {
                continue;
            };
            let ingredients = ingredients
                .iter()
                .filter_map(|ingredient| {
                    let ingredient = ingredient.as_array()?;
                    Some((
                        ingredient.first()?.as_i64()?,
                        ingredient
                            .get(1)
                            .and_then(serde_json::Value::as_i64)
                            .unwrap_or(1),
                    ))
                })
                .collect();
            index.recipes.insert(id, ingredients);
        }

        index
    }

    /// Ingrédients de l'objet `id` — `(id de l'ingrédient, quantité)`, vide si l'objet n'a pas de
    /// recette. Miroir du champ `recipe` de `GET /api/v1/items/{id}` côté web.
    pub fn recipe(&self, id: i64) -> &[(i64, i64)] {
        self.recipes.get(&id).map_or(&[], Vec::as_slice)
    }

    /// Les objets qui portent le nom `name` (comparaison normalisée), ids croissants — **vide**
    /// quand il n'y en a qu'un : rien à départager. Miroir de
    /// `CatalogService.findAllWakfuItemEntriesByName` (dépôt web), dont le site se sert pour
    /// proposer la correction d'un objet du butin ou d'un achat.
    pub fn item_homonyms(&self, name: &str) -> &[i64] {
        self.item_homonyms
            .get(&normalize_wakfu_name(name))
            .map_or(&[], Vec::as_slice)
    }

    /// Nom fr d'un objet par id — `None` s'il n'est pas au référentiel.
    pub fn item_name(&self, id: i64) -> Option<&str> {
        self.items_by_id.get(&id).map(|entry| entry.name.as_str())
    }

    /// Les objets dont le nom **contient** la requête, triés par nom.
    ///
    /// Miroir de `WakfuSearchService.searchItems` (dépôt web) : une simple recherche de
    /// sous-chaîne sur le nom normalisé, triée alphabétiquement — **pas** de priorité au préfixe,
    /// que le web n'a pas non plus. Sert le champ d'ajout de l'onglet « Alertes ».
    ///
    /// **`limit` n'existe pas côté web**, qui rend toute la liste dans un panneau que le
    /// navigateur fait défiler. Le champ d'ajout d'alerte passe `usize::MAX` depuis le
    /// 2026-09-12 : une limite de quarante y tronquait aussi la bande de filtres, calculée sur
    /// la liste rendue (« bouftou » : cinq catégories ici contre huit sur le site). Le coût qui
    /// justifiait la coupe n'existe pas — 115 résultats sur 16 302 objets en moins d'une
    /// demi-milliseconde, mesuré sur le catalogue réel (`examples/bench-search.rs`, jetable).
    /// Le paramètre reste pour un appelant qui n'aurait besoin que des premières entrées.
    ///
    /// Une requête plus courte que `min_len` ne cherche rien et renvoie une liste vide : c'est le
    /// seuil du champ (`MIN_QUERY_LENGTH` côté web), imposé ici plutôt que laissé à l'appelant
    /// pour que le balayage n'ait même pas lieu.
    pub fn search_items(&self, query: &str, min_len: usize, limit: usize) -> Vec<ItemSuggestion> {
        let normalized = normalize_wakfu_name(query);
        if normalized.chars().count() < min_len {
            return Vec::new();
        }
        self.searchable_items
            .iter()
            .filter(|item| item.normalized.contains(&normalized))
            .take(limit)
            .filter_map(|item| {
                let entry = self.items_by_id.get(&item.id)?;
                Some(ItemSuggestion {
                    id: item.id,
                    name: item.name.clone(),
                    rarity: entry.rarity,
                    category: entry.category,
                    icon: entry.icon.clone(),
                })
            })
            .collect()
    }

    /// Les monstres dont le nom **contient** la requête, triés par nom — miroir exact de
    /// [`CatalogIndex::search_items`] pour l'autre moitié du domaine « les deux ».
    ///
    /// Même seuil de longueur, même recherche de sous-chaîne sans priorité au préfixe, même absence
    /// de limite utile (`usize::MAX` chez l'appelant) : ce qui vaut pour seize mille objets vaut a
    /// fortiori pour le référentiel de monstres, bien plus petit.
    pub fn search_monsters(
        &self,
        query: &str,
        min_len: usize,
        limit: usize,
    ) -> Vec<MonsterSuggestion> {
        let normalized = normalize_wakfu_name(query);
        if normalized.chars().count() < min_len {
            return Vec::new();
        }
        self.searchable_monsters
            .iter()
            .filter(|monster| monster.normalized.contains(&normalized))
            .take(limit)
            .filter_map(|monster| {
                let entry = self.monsters_by_id.get(&monster.id)?;
                Some(MonsterSuggestion {
                    id: monster.id,
                    name: monster.name.clone(),
                    icon: entry.icon.clone(),
                    classification: entry.classification(),
                })
            })
            .collect()
    }

    /// Résout l'icône d'un objet — `catalog_id` (capturé sans ambiguïté à l'ajout du suivi, voir
    /// `overlay_engine::WatchlistEntry::catalog_id`) prioritaire sur le nom, miroir de la même
    /// préférence côté web (`findWakfuItemEntryById` avant `findWakfuItemEntry(name)` partout où
    /// l'id est déjà connu). `None` si le catalogue n'est pas encore chargé ou si l'objet n'y est
    /// pas trouvé — jamais une erreur, l'appelant retombe sur l'icône générique dans les deux cas.
    pub fn find_item_icon(&self, name: &str, catalog_id: Option<i64>) -> Option<IconRef> {
        self.find_item_entry(name, catalog_id)
            .map(|entry| entry.icon.clone())
    }

    /// Rareté d'un objet — miroir de `getWakfuItemRarity` (`wakfu-item-rarity.data.ts`), même
    /// repli sur `Common` pour un objet non résolu (catalogue pas encore chargé, ou nom introuvable
    /// — ex. ajouté au suivi sous un nom que le référentiel ne connaît pas).
    pub fn find_item_rarity(&self, name: &str, catalog_id: Option<i64>) -> WakfuRarity {
        self.find_item_entry(name, catalog_id)
            .map_or(WakfuRarity::Common, |entry| entry.rarity)
    }

    /// Catégorie large d'un objet — miroir de `getWakfuItemCategory` (`wakfu-item-category.data.
    /// ts`), même repli sur `Misc` pour un objet non résolu (catalogue pas encore chargé, ou nom
    /// introuvable).
    ///
    /// C'est ce qui permet à la bande de filtres de l'autocomplétion de n'afficher que les
    /// catégories réellement présentes dans les résultats — sans elle, `IconKind::ItemCategory`
    /// sait construire l'URL d'une icône que rien ne sait choisir.
    pub fn find_item_category(&self, name: &str, catalog_id: Option<i64>) -> WakfuItemCategory {
        self.find_item_entry(name, catalog_id)
            .map_or(WakfuItemCategory::Misc, |entry| entry.category)
    }

    fn find_item_entry(&self, name: &str, catalog_id: Option<i64>) -> Option<&ItemEntry> {
        if let Some(id) = catalog_id {
            if let Some(entry) = self.items_by_id.get(&id) {
                return Some(entry);
            }
        }
        self.items_by_name.get(&normalize_wakfu_name(name))
    }

    /// A-t-il une recette de craft ? Miroir du booléen `hasRecipe` du référentiel — le drapeau
    /// seul ; les ingrédients se lisent par [`CatalogIndex::recipe`]. `false` pour un objet non
    /// résolu, comme `find_item_rarity`.
    pub fn find_item_has_recipe(&self, name: &str, catalog_id: Option<i64>) -> bool {
        self.find_item_entry(name, catalog_id)
            .is_some_and(|entry| entry.has_recipe)
    }

    /// Id Ankama d'un objet par NOM SEUL — miroir de `itemPayload`/`HistorySyncService.monsterId`
    /// (`history-sync.service.ts`) : sert à remplir `itemId`/`monsterId` (L5, §7.1 du plan) à partir
    /// d'un nom brut lu dans le log, jamais l'inverse (contrairement à `find_item_icon`, qui
    /// préfère un id déjà connu). `None` si le catalogue n'est pas encore chargé ou si l'objet n'y
    /// est pas trouvé — l'appelant retombe alors sur le nom brut (`itemName`), jamais une erreur.
    pub fn find_item_id(&self, name: &str) -> Option<i64> {
        self.items_by_name
            .get(&normalize_wakfu_name(name))
            .map(|entry| entry.id)
    }

    /// Le monstre d'id `id` est-il au référentiel ? Sert là où le serveur faisait une jointure
    /// stricte `monsters.id = fight_participants.monster_id` (`overlay-history`, type de combat) :
    /// un id inconnu n'y comptait pas, même si le nom, lui, aurait été reconnu.
    pub fn has_monster_id(&self, id: i64) -> bool {
        self.monsters_by_id.contains_key(&id)
    }

    /// Miroir de `find_item_id` pour un monstre — voir `HistorySyncService.monsterId`.
    pub fn find_monster_id(&self, name: &str) -> Option<i64> {
        self.monsters_by_name
            .get(&normalize_wakfu_name(name))
            .map(|entry| entry.id)
    }

    /// Miroir de `find_item_icon` pour un monstre.
    pub fn find_monster_icon(&self, name: &str, catalog_id: Option<i64>) -> Option<IconRef> {
        self.find_monster_entry(name, catalog_id)
            .map(|entry| entry.icon.clone())
    }

    /// Classement boss/archimonstre/dominant d'un monstre — voir `MonsterClassification`.
    /// `MonsterClassification::None` pour un monstre non résolu ou sans classement particulier,
    /// jamais une erreur (même repli que le reste de ce module).
    pub fn find_monster_classification(
        &self,
        name: &str,
        catalog_id: Option<i64>,
    ) -> MonsterClassification {
        self.find_monster_entry(name, catalog_id)
            .map_or(MonsterClassification::None, MonsterEntry::classification)
    }

    /// Id de famille de monstre (`monster_families.id`, voir `monster_family.rs`) — `None` si le
    /// monstre n'a pas de famille encyclopédie connue (28 sur 851 au référentiel actuel, voir doc
    /// serveur) ou n'est pas résolu.
    pub fn find_monster_family_id(&self, name: &str, catalog_id: Option<i64>) -> Option<i64> {
        self.find_monster_entry(name, catalog_id)
            .and_then(|entry| entry.family_id)
    }

    /// Drapeau `isArchi` BRUT — contrairement à `find_monster_classification` (qui priorise
    /// `boss > archi > dominant`, donc masque `isArchi` pour un monstre qui est AUSSI un boss),
    /// cette méthode répond directement à la question "cette entrée porte-t-elle le drapeau
    /// archimonstre ?", sans considération de priorité. Miroir de `entry?.isArchi === true`
    /// (`HistorySyncService.hasArchiEnemy`, `dungeon-run-grouping.util.ts`) : nécessaire pour le
    /// créneau "archimonstre pré-boss" du regroupement de donjon (`dungeon_run.rs`), où un combat
    /// SANS boss doit être reconnu comme contenant un archimonstre même si celui-ci était,
    /// ailleurs, aussi classé boss.
    pub fn find_monster_is_archi(&self, name: &str, catalog_id: Option<i64>) -> bool {
        self.find_monster_entry(name, catalog_id)
            .is_some_and(|entry| entry.is_archi)
    }

    fn find_monster_entry(&self, name: &str, catalog_id: Option<i64>) -> Option<&MonsterEntry> {
        if let Some(id) = catalog_id {
            if let Some(entry) = self.monsters_by_id.get(&id) {
                return Some(entry);
            }
        }
        self.monsters_by_name.get(&normalize_wakfu_name(name))
    }

    pub fn is_empty(&self) -> bool {
        self.items_by_id.is_empty() && self.monsters_by_id.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> serde_json::Value {
        serde_json::json!({
            "items": [
                // raritySortOrder=2 -> "rare" (voir rarity_from_sort_order). hasRecipe=0.
                [24029, "Larme d'Ogrest", 1234, 2, 0, 1],
                // hasRecipe=1 — objet craftable, voir find_item_has_recipe.
                [9001, "Pain de Craqueleur", 4321, 1, 1, 6],
            ],
            "monsters": [
                // isBoss=1, pas de famille (-1).
                [24875, "El Pochito", "5421", -1, 1, 0, 0],
                // family=42, isArchi=1.
                [501, "Bwork Archi", "9999", 42, 0, 1, 0],
                // family=42, isDominant=1 — même famille que le précédent, classement différent.
                [502, "Bwork Dominant", "8888", 42, 0, 0, 1],
                // aucun classement particulier ni famille.
                [503, "Bwork Lambda", "7777", -1, 0, 0, 0],
            ],
            // Le Pain de Craqueleur se fait avec deux Larmes d'Ogrest et un ingrédient inconnu.
            "recipes": [
                [9001, [[24029, 2], [777, 1]]],
            ],
        })
    }

    #[test]
    fn les_homonymes_d_un_objet_sont_listes_par_id() {
        let mut data = sample();
        data["items"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!([21602, "Larme d'Ogrest", 1235, 4, 0, 1]));
        let index = CatalogIndex::from_json(&data);
        assert_eq!(index.item_homonyms("LARME D'OGREST"), &[21602, 24029]);
        assert!(
            index.item_homonyms("Pain de Craqueleur").is_empty(),
            "un nom porté par un seul objet n'a rien à départager"
        );
    }

    #[test]
    fn resout_un_objet_par_id() {
        let index = CatalogIndex::from_json(&sample());
        let icon = index.find_item_icon("peu importe", Some(24029)).unwrap();
        assert_eq!(icon.kind, IconKind::Item);
        assert_eq!(icon.gfx_id, "1234");
    }

    #[test]
    fn resout_un_objet_par_nom_insensible_a_la_casse_et_aux_accents() {
        let index = CatalogIndex::from_json(&sample());
        let icon = index.find_item_icon("larme d'ogrest", None).unwrap();
        assert_eq!(icon.gfx_id, "1234");
    }

    #[test]
    fn resout_la_rarete_dun_objet_par_id() {
        let index = CatalogIndex::from_json(&sample());
        assert_eq!(
            index.find_item_rarity("peu importe", Some(24029)),
            WakfuRarity::Rare
        );
    }

    #[test]
    fn objet_non_resolu_retombe_sur_la_rarete_commune() {
        let index = CatalogIndex::from_json(&sample());
        assert_eq!(
            index.find_item_rarity("Introuvable", None),
            WakfuRarity::Common
        );
    }

    #[test]
    fn resout_un_monstre_par_id_avec_un_gfx_id_texte() {
        let index = CatalogIndex::from_json(&sample());
        let icon = index.find_monster_icon("peu importe", Some(24875)).unwrap();
        assert_eq!(icon.kind, IconKind::Monster);
        assert_eq!(icon.gfx_id, "5421");
    }

    #[test]
    fn resout_lid_dun_objet_par_nom_seul() {
        let index = CatalogIndex::from_json(&sample());
        assert_eq!(index.find_item_id("larme d'ogrest"), Some(24029));
        assert_eq!(index.find_item_id("Introuvable"), None);
    }

    #[test]
    fn resout_lid_dun_monstre_par_nom_seul() {
        let index = CatalogIndex::from_json(&sample());
        assert_eq!(index.find_monster_id("el pochito"), Some(24875));
        assert_eq!(index.find_monster_id("Introuvable"), None);
    }

    #[test]
    fn resout_le_drapeau_de_recette() {
        let index = CatalogIndex::from_json(&sample());
        assert!(index.find_item_has_recipe("peu importe", Some(9001)));
        assert!(!index.find_item_has_recipe("peu importe", Some(24029)));
        assert!(!index.find_item_has_recipe("Introuvable", None));
    }

    #[test]
    fn lit_les_ingredients_dune_recette() {
        let index = CatalogIndex::from_json(&sample());
        assert_eq!(index.recipe(9001), &[(24029, 2), (777, 1)]);
        assert!(index.recipe(24029).is_empty());
        assert_eq!(index.item_name(24029), Some("Larme d'Ogrest"));
        assert_eq!(index.item_name(777), None);
    }

    #[test]
    fn une_ligne_mal_formee_est_ignoree_sans_perdre_les_autres() {
        let index = CatalogIndex::from_json(&serde_json::json!({
            "items": [
                [1, "Complet", 10, 1, 0, 1],
                [2, "Tronqué", 20],
                "pas un tuple",
                [3, "Gfx texte", "30", 2, 0, 1],
            ],
        }));
        assert!(index.find_item_icon("complet", None).is_some());
        assert!(index.find_item_icon("tronqué", None).is_none());
        assert_eq!(
            index.find_item_icon("gfx texte", None).unwrap().gfx_id,
            "30"
        );
    }

    #[test]
    fn classe_un_boss() {
        let index = CatalogIndex::from_json(&sample());
        assert_eq!(
            index.find_monster_classification("peu importe", Some(24875)),
            MonsterClassification::Boss
        );
    }

    #[test]
    fn classe_un_archimonstre_et_un_dominant_distinctement() {
        let index = CatalogIndex::from_json(&sample());
        assert_eq!(
            index.find_monster_classification("peu importe", Some(501)),
            MonsterClassification::Archi
        );
        assert_eq!(
            index.find_monster_classification("peu importe", Some(502)),
            MonsterClassification::Dominant
        );
    }

    #[test]
    fn drapeau_archi_brut_reste_disponible_meme_derriere_un_classement_boss() {
        let index = CatalogIndex::from_json(&sample());
        assert!(index.find_monster_is_archi("peu importe", Some(501)));
        assert!(!index.find_monster_is_archi("peu importe", Some(502))); // dominant, pas archi
        assert!(!index.find_monster_is_archi("peu importe", Some(24875))); // boss, pas archi
        assert!(!index.find_monster_is_archi("Introuvable", None));
    }

    #[test]
    fn monstre_sans_classement_ni_famille_retombe_sur_none() {
        let index = CatalogIndex::from_json(&sample());
        assert_eq!(
            index.find_monster_classification("peu importe", Some(503)),
            MonsterClassification::None
        );
        assert_eq!(index.find_monster_family_id("peu importe", Some(503)), None);
        assert_eq!(
            index.find_monster_classification("Introuvable", None),
            MonsterClassification::None
        );
    }

    #[test]
    fn resout_lid_de_famille_dun_monstre_par_nom() {
        let index = CatalogIndex::from_json(&sample());
        assert_eq!(index.find_monster_family_id("bwork archi", None), Some(42));
    }

    #[test]
    fn ordre_de_priorite_boss_gt_archi_gt_dominant_gt_none() {
        use MonsterClassification::{Archi, Boss, Dominant, None as ClNone};
        assert!(Boss > Archi);
        assert!(Archi > Dominant);
        assert!(Dominant > ClNone);
    }

    #[test]
    fn objet_inconnu_renvoie_none_sans_paniquer() {
        let index = CatalogIndex::from_json(&sample());
        assert!(index.find_item_icon("Inconnu", None).is_none());
        assert!(index.find_item_icon("Inconnu", Some(999)).is_none());
    }

    #[test]
    fn catalogue_absent_ou_vide_ne_plante_pas() {
        let index = CatalogIndex::from_json(&serde_json::json!({}));
        assert!(index.is_empty());
        assert!(index.find_item_icon("quoi que ce soit", None).is_none());
    }

    #[test]
    fn image_path_utilise_le_bon_sous_dossier() {
        let item = IconRef {
            kind: IconKind::Item,
            gfx_id: "1234".to_string(),
        };
        assert_eq!(item.image_path(), "items/1234.png");
        assert_eq!(item.image_paths(), vec!["items/1234.png"]);
        let monster = IconRef {
            kind: IconKind::Monster,
            gfx_id: "5421".to_string(),
        };
        assert_eq!(monster.image_path(), "monsters/5421.png");
        assert_eq!(
            monster.image_paths(),
            vec!["monsters/5421.png", "monsterIllustrations/5421.png"]
        );
        assert_eq!(
            IconRef::for_rarity(WakfuRarity::Mythical).image_path(),
            "rarities/3.png"
        );
        assert_eq!(
            IconRef::for_item_category(WakfuItemCategory::Resources).image_path(),
            "itemTypes/226.png"
        );
    }

    /// Seul un monstre a une seconde source (`monsterIllustrations`), toujours APRÈS `monsters`
    /// — même ordre que `monsterImageCandidates` côté web ; un objet n'en a qu'une.
    #[test]
    fn un_monstre_a_deux_sources_dimage_dans_lordre_du_web() {
        let monster = IconRef {
            kind: IconKind::Monster,
            gfx_id: "5421".to_string(),
        };
        assert_eq!(
            monster.image_paths(),
            vec![
                "monsters/5421.png".to_string(),
                "monsterIllustrations/5421.png".to_string(),
            ]
        );
        let item = IconRef {
            kind: IconKind::Item,
            gfx_id: "1234".to_string(),
        };
        assert_eq!(item.image_paths(), vec![item.image_path()]);
        assert_eq!(
            IconRef::for_rarity(WakfuRarity::Mythical)
                .image_paths()
                .len(),
            1
        );
    }

    #[test]
    fn resout_la_categorie_dun_objet() {
        let index = CatalogIndex::from_json(&sample());
        // categorySortOrder=1 dans le jeu d'essai.
        assert_eq!(
            index.find_item_category("Larme d'Ogrest", None),
            WakfuItemCategory::Resources
        );
        // categorySortOrder=6, et résolu par id plutôt que par nom.
        assert_eq!(
            index.find_item_category("peu importe", Some(9001)),
            WakfuItemCategory::Craft
        );
    }

    #[test]
    fn objet_non_resolu_retombe_sur_divers() {
        let index = CatalogIndex::from_json(&sample());
        assert_eq!(
            index.find_item_category("Inconnu au bataillon", None),
            WakfuItemCategory::Misc
        );
        let vide = CatalogIndex::from_json(&serde_json::json!({}));
        assert_eq!(
            vide.find_item_category("quoi que ce soit", Some(1)),
            WakfuItemCategory::Misc
        );
    }

    /// L'ordre de tri encode la catégorie dans l'index compact ; le numéro d'icône vient de
    /// l'encyclopédie. Les confondre rangerait chaque objet sous le mauvais pictogramme — et rien
    /// ne le signalerait, les deux étant de simples entiers.
    #[test]
    fn ordre_de_tri_et_numero_dicone_sont_deux_tables_distinctes() {
        for (ordre, categorie) in [
            (0, WakfuItemCategory::Equipment),
            (1, WakfuItemCategory::Resources),
            (2, WakfuItemCategory::Sublimations),
            (3, WakfuItemCategory::Harvests),
            (4, WakfuItemCategory::HavenBag),
            (5, WakfuItemCategory::Cosmetics),
            (6, WakfuItemCategory::Craft),
            (7, WakfuItemCategory::Misc),
        ] {
            assert_eq!(WakfuItemCategory::from_sort_order(ordre), categorie);
            assert_ne!(
                i32::try_from(ordre).unwrap(),
                categorie.icon_number(),
                "l'ordre de tri {ordre} ne doit jamais servir de numéro d'icône"
            );
        }
        // Un ordre inconnu range dans « Divers » plutôt que de faire disparaître l'objet.
        assert_eq!(
            WakfuItemCategory::from_sort_order(99),
            WakfuItemCategory::Misc
        );
    }

    /// Les huit numéros de catégorie, la table entière — même raison que pour les gemmes : ce sont
    /// des ids recopiés de l'encyclopédie, une ligne fausse affiche le mauvais pictogramme sans
    /// rien casser.
    #[test]
    fn chaque_categorie_a_son_numero_dicone() {
        for (categorie, attendu) in [
            (WakfuItemCategory::Equipment, 109),
            (WakfuItemCategory::Resources, 226),
            (WakfuItemCategory::Sublimations, 602),
            (WakfuItemCategory::Harvests, 237),
            (WakfuItemCategory::HavenBag, 295),
            (WakfuItemCategory::Cosmetics, 525),
            (WakfuItemCategory::Craft, 761),
            (WakfuItemCategory::Misc, 385),
        ] {
            assert_eq!(categorie.icon_number(), attendu, "catégorie {categorie:?}");
        }
    }

    /// « Tout » et « Monstres » vivent dans le même dossier que les catégories sans en être :
    /// leurs numéros ne doivent donc jamais entrer en collision avec l'un des huit.
    #[test]
    fn tout_et_monstres_ne_sont_pas_des_categories() {
        let hors_categorie = ["-1", "282"];
        assert_eq!(
            IconRef::for_all_categories().image_path(),
            "itemTypes/-1.png"
        );
        assert_eq!(
            IconRef::for_monster_category().image_path(),
            "itemTypes/282.png"
        );
        for categorie in [
            WakfuItemCategory::Equipment,
            WakfuItemCategory::Resources,
            WakfuItemCategory::Sublimations,
            WakfuItemCategory::Harvests,
            WakfuItemCategory::HavenBag,
            WakfuItemCategory::Cosmetics,
            WakfuItemCategory::Craft,
            WakfuItemCategory::Misc,
        ] {
            let numero = categorie.icon_number().to_string();
            assert!(
                !hors_categorie.contains(&numero.as_str()),
                "{categorie:?} réutilise un numéro réservé"
            );
        }
    }

    /// Les huit gemmes, une par rareté — la table entière plutôt qu'un échantillon : c'est une
    /// correspondance recopiée d'un autre dépôt, une seule ligne fausse suffit à afficher la
    /// mauvaise gemme.
    #[test]
    fn chaque_rarete_a_son_numero_de_gemme() {
        for (rarity, attendu) in [
            (WakfuRarity::Old, 0),
            (WakfuRarity::Common, 1),
            (WakfuRarity::Rare, 2),
            (WakfuRarity::Mythical, 3),
            (WakfuRarity::Legendary, 4),
            (WakfuRarity::Relic, 5),
            (WakfuRarity::Memory, 6),
            (WakfuRarity::Epic, 7),
        ] {
            assert_eq!(rarity_icon_number(rarity), attendu, "rareté {rarity:?}");
        }
    }

    /// **Le piège**, verrouillé : ordre de tri et numéro de gemme coïncident jusqu'à
    /// `Legendary` puis se croisent. Écrire l'un à la place de l'autre ne casse rien — ça affiche
    /// simplement la gemme d'une autre rareté pour ces trois-là.
    #[test]
    fn les_deux_tables_de_rarete_divergent_bien() {
        for (ordre, rarity) in [
            (5, WakfuRarity::Memory),
            (6, WakfuRarity::Epic),
            (7, WakfuRarity::Relic),
        ] {
            assert_eq!(rarity_from_sort_order(ordre), rarity);
            assert_ne!(
                u8::try_from(ordre).unwrap(),
                rarity_icon_number(rarity),
                "l'ordre de tri {ordre} et le numéro de gemme de {rarity:?} ne doivent PAS \
                 coïncider — si cette table change côté web, les deux doivent être remises à jour \
                 ensemble"
            );
        }
    }
}
