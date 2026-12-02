//! Vue **Combats** — port de `features/fight-history/` (site) : recherche sur les combattants et
//! le butin, groupes par jour repliables (avec « Tout replier »), runs de donjon réunis sous une
//! entrée repliable, et pour chaque combat son résumé (heure, illustration, résultat, tours et
//! durée) puis, déplié, son détail : alliés et ennemis en dégâts, armure ou soins, butin et XP.
//!
//! Le modèle ([`entries`], [`matches`], [`illustration`]) est séparé du rendu : c'est lui que les
//! tests comparent au site.
//!
//! Un clic sur un combattant déplie ses sorts (nom, part par élément, total), lus dans la base à
//! la demande ([`HistoryStore::participant_spells`]) puis gardés jusqu'au prochain changement de la
//! base.
//!
//! Le butin d'un combat se filtre et se trie (nom, quantité, rareté) ; la recherche et le tri sont
//! partagés par tous les combats dépliés, comme sur le site.
//!
//! **Écarts** : pas de vue par tour (la base locale ne garde pas les dégâts tour par tour) ; un
//! reclic sur le tri actif n'en inverse pas le sens (`design::switch` ne signale pas ce clic).

use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use egui::{Align2, Color32, Rect, Sense, Ui};
use overlay_engine::roster::normalize_wakfu_name;
use overlay_engine::{CatalogIndex, DungeonIndex, IconRef, WakfuDungeonType, WakfuRarity};
use overlay_history::read::{FightRow, ItemLine, ParticipantRow, SpellColumn, SpellLine};
use overlay_history::{EntryKind, HistoryStore};

use super::items::{self, CompactRow, ListState};
use super::{format, reattribution, suppression, HistoryContext};
use crate::design::{self, text, tokens};
use crate::remote_icons::RemoteIconTextures;

/// Une ligne de la liste : un combat seul, ou les combats d'un même run de donjon (du plus récent
/// au plus ancien, le combat de boss le plus récent en tête).
#[derive(Debug)]
pub enum Entry<'a> {
    Single(&'a FightRow),
    Run {
        dungeon_id: Option<i64>,
        fights: Vec<&'a FightRow>,
    },
}

impl<'a> Entry<'a> {
    /// Le combat qui représente l'entrée (son heure, son jour).
    pub fn representative(&self) -> &'a FightRow {
        match self {
            Entry::Single(fight) => fight,
            Entry::Run { fights, .. } => fights[0],
        }
    }

    pub fn fights(&self) -> &[&'a FightRow] {
        match self {
            Entry::Single(fight) => std::slice::from_ref(fight),
            Entry::Run { fights, .. } => fights,
        }
    }

    /// Clé stable de l'entrée (repli d'un run).
    pub fn key(&self) -> i64 {
        self.representative().id
    }
}

/// Les entrées de la liste : les combats qui partagent une clé de run (`dungeon_run_key`, posée
/// à l'écriture comme le serveur le faisait) sont réunis, à la place du plus récent d'entre eux.
pub fn entries<'a>(fights: &[&'a FightRow]) -> Vec<Entry<'a>> {
    let mut by_key: HashMap<&str, Vec<&FightRow>> = HashMap::new();
    for fight in fights {
        if let Some(key) = fight.dungeon_run_key.as_deref() {
            by_key.entry(key).or_default().push(fight);
        }
    }
    let mut placed: HashSet<&str> = HashSet::new();
    let mut entries = Vec::new();
    for fight in fights {
        match fight.dungeon_run_key.as_deref() {
            // Un combat d'un run déjà placé (à la place du plus récent de ses combats).
            Some(key) if placed.contains(key) => {}
            Some(key) if by_key.get(key).is_some_and(|run| run.len() > 1) => {
                if placed.insert(key) {
                    let run = by_key.remove(key).unwrap_or_default();
                    let dungeon_id = run.iter().find_map(|fight| fight.dungeon_id);
                    entries.push(Entry::Run {
                        dungeon_id,
                        fights: run,
                    });
                }
            }
            _ => entries.push(Entry::Single(fight)),
        }
    }
    entries
}

/// Un combat retenu par la recherche (`fightSearchHaystack` du site) : un combattant, allié ou
/// ennemi, ou un objet du butin. `query` est déjà normalisée.
pub fn matches(fight: &FightRow, query: &str, catalog: &CatalogIndex) -> bool {
    query.is_empty()
        || fight
            .participants
            .iter()
            .any(|p| normalize_wakfu_name(&p.name).contains(query))
        || fight
            .loot
            .iter()
            .any(|line| normalize_wakfu_name(&items::item_name(line, catalog)).contains(query))
}

/// L'illustration d'un combat (`resolveFightImageInfo`) : le boss d'un donjon, sinon un
/// archimonstre, sinon l'ennemi le plus nombreux, sinon celui qui a fait le plus de dégâts — à
/// égalité de dégâts, un ennemi qui a une icône (2026-11-28 : un combat où personne n'avait
/// frappé montrait le dernier ennemi, un Tristepin sans image, plutôt qu'un monstre).
pub fn illustration<'a>(
    fight: &'a FightRow,
    catalog: &CatalogIndex,
    dungeons: &DungeonIndex,
) -> Option<&'a ParticipantRow> {
    let enemies: Vec<&ParticipantRow> = fight.participants.iter().filter(|p| !p.is_ally).collect();
    if let Some(boss) = enemies.iter().find(|p| {
        p.monster_id
            .is_some_and(|id| dungeons.find_by_boss_monster_id(id).is_some())
    }) {
        return Some(boss);
    }
    if let Some(archi) = enemies
        .iter()
        .find(|p| catalog.find_monster_is_archi(&p.name, p.monster_id))
    {
        return Some(archi);
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for enemy in &enemies {
        *counts.entry(enemy.name.as_str()).or_default() += 1;
    }
    let most = counts.values().copied().max().unwrap_or(0);
    if most > 1 && counts.values().filter(|&&count| count == most).count() == 1 {
        return enemies
            .iter()
            .find(|p| counts[p.name.as_str()] == most)
            .copied();
    }
    enemies.into_iter().max_by_key(|p| {
        (
            p.damage,
            catalog.find_monster_icon(&p.name, p.monster_id).is_some(),
        )
    })
}

/// Le regroupement de la liste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroupMode {
    /// Par jour (Aujourd'hui, Hier, date).
    #[default]
    Day,
    /// Par donjon, puis par famille de monstres (« Donjons & familles »).
    Type,
}

/// Un groupe repliable de la liste.
#[derive(Debug)]
pub struct FightGroup<'e, 'a> {
    /// Clé stable (état replié), propre au regroupement.
    pub key: String,
    pub label: String,
    /// « 3 combats », « 2 donjons ».
    pub count: String,
    /// Titre de section à peindre AVANT ce groupe (premier groupe d'une section).
    pub section: Option<String>,
    /// Vignette de la ligne (`imageUrl` du site) : l'illustration du donjon ou de la famille ;
    /// aucune pour un jour.
    pub image: Option<IconRef>,
    pub entries: Vec<&'e Entry<'a>>,
}

fn fights_in(entries: &[&Entry]) -> usize {
    entries.iter().map(|entry| entry.fights().len()).sum()
}

/// Groupes par jour local du combat représentatif.
pub fn day_groups<'e, 'a>(entries: &[&'e Entry<'a>], today: NaiveDate) -> Vec<FightGroup<'e, 'a>> {
    items::group_by_day(
        entries.iter().copied(),
        |entry| entry.representative().started_at,
        items::SortOrder::Newest,
    )
    .into_iter()
    .map(|(day, entries)| FightGroup {
        key: format!("jour:{day}"),
        label: format::relative_day(day, today),
        count: fight_count(fights_in(&entries)),
        section: None,
        image: None,
        entries,
    })
    .collect()
}

/// Ordre des sections de donjon (`DUNGEON_TYPE_ORDER`) et leurs titres.
pub(super) const DUNGEON_SECTIONS: [(WakfuDungeonType, &str); 9] = [
    (WakfuDungeonType::TwoRooms, "Donjon 2 salles"),
    (WakfuDungeonType::ThreeRooms, "Donjon 3 salles"),
    (WakfuDungeonType::FourRooms, "Donjon 4 salles"),
    (WakfuDungeonType::ThreePlayers, "Donjon 3 joueurs"),
    (WakfuDungeonType::UltimateBoss, "Boss ultime"),
    (WakfuDungeonType::Breach, "Brèche"),
    (WakfuDungeonType::UltimateBreach, "Brèche ultime"),
    (WakfuDungeonType::Arcade, "Donjon arcade"),
    // Faux donjon (Donjon Chacha) : à part des vrais donjons à salles, sans pierre.
    (WakfuDungeonType::PseudoThreeRooms, "Donjon hors classement"),
];

/// Groupes « Donjons & familles » (`buildTypeGroups` du site) : un groupe par donjon, rangé sous
/// la section de son type, dans l'ordre fixe du site ; puis, sous « Familles », un groupe par
/// famille de monstres de l'illustration du combat. Dans une section, les groupes gardent l'ordre
/// chronologique de leur première entrée.
///
/// Un groupe de famille porte le nom de la famille ; sans lui (référentiel pas encore chargé,
/// monstre sans famille), le repli du site : le monstre représentatif le plus fréquent du groupe.
pub fn type_groups<'e, 'a>(
    entries: &[&'e Entry<'a>],
    catalog: &CatalogIndex,
    dungeons: &DungeonIndex,
) -> Vec<FightGroup<'e, 'a>> {
    struct Bucket<'e, 'a> {
        key: String,
        dungeon: Option<(WakfuDungeonType, String)>,
        picture: Option<IconRef>,
        family: Option<i64>,
        names: Vec<(String, usize)>,
        entries: Vec<&'e Entry<'a>>,
    }
    let mut buckets: Vec<Bucket> = Vec::new();
    for entry in entries {
        let dungeon_id = match entry {
            Entry::Run { dungeon_id, .. } => *dungeon_id,
            Entry::Single(fight) => fight.dungeon_id,
        };
        let dungeon = dungeon_id.and_then(|id| dungeons.find_by_id(id));
        let face = illustration(entry.representative(), catalog, dungeons);
        let family = match (dungeon, face) {
            (None, Some(face)) => catalog.find_monster_family_id(&face.name, face.monster_id),
            _ => None,
        };
        let key = match (dungeon, face, family) {
            (Some(dungeon), _, _) => format!("donjon:{}", dungeon.id),
            (None, _, Some(family)) => format!("famille:{family}"),
            (None, Some(face), None) => format!("monstre:{}", face.name),
            (None, None, _) => "autre".to_string(),
        };
        let position = match buckets.iter().position(|bucket| bucket.key == key) {
            Some(position) => position,
            None => {
                buckets.push(Bucket {
                    key,
                    dungeon: dungeon.map(|d| (d.dungeon_type, d.fr.clone())),
                    picture: dungeon.and_then(|d| d.picture.clone()),
                    family,
                    names: Vec::new(),
                    entries: Vec::new(),
                });
                buckets.len() - 1
            }
        };
        let bucket = &mut buckets[position];
        bucket.entries.push(entry);
        if let Some(face) = face {
            match bucket.names.iter_mut().find(|(name, _)| *name == face.name) {
                Some((_, count)) => *count += 1,
                None => bucket.names.push((face.name.clone(), 1)),
            }
        }
    }
    let mut groups = Vec::new();
    for (dungeon_type, title) in DUNGEON_SECTIONS {
        let mut first = true;
        for bucket in buckets
            .iter()
            .filter(|bucket| bucket.dungeon.as_ref().map(|(t, _)| *t) == Some(dungeon_type))
        {
            let count = bucket.entries.len();
            groups.push(FightGroup {
                key: format!("type:{}", bucket.key),
                label: bucket
                    .dungeon
                    .as_ref()
                    .map_or_else(String::new, |(_, name)| name.clone()),
                count: if count == 1 {
                    "1 donjon".to_string()
                } else {
                    format!("{count} donjons")
                },
                section: first.then(|| title.to_string()),
                image: bucket.picture.clone(),
                entries: bucket.entries.clone(),
            });
            first = false;
        }
    }
    let mut first = true;
    for bucket in buckets.iter().filter(|bucket| bucket.dungeon.is_none()) {
        // Le nom de la famille, sinon le premier nom le plus fréquent (ordre d'apparition à
        // égalité).
        let most_frequent = || {
            bucket
                .names
                .iter()
                .fold(None::<&(String, usize)>, |best, candidate| match best {
                    Some(best) if best.1 >= candidate.1 => Some(best),
                    _ => Some(candidate),
                })
                .map_or_else(|| "Autres combats".to_string(), |(name, _)| name.clone())
        };
        let label = bucket
            .family
            .and_then(super::family_name)
            .map_or_else(most_frequent, str::to_string);
        groups.push(FightGroup {
            key: format!("type:{}", bucket.key),
            label,
            count: fight_count(fights_in(&bucket.entries)),
            section: first.then(|| "Familles".to_string()),
            image: bucket.family.and_then(super::family_picture),
            entries: bucket.entries.clone(),
        });
        first = false;
    }
    groups
}

/// `3 min 12sec.` — `formatDuration` du site.
pub fn duration(ms: i64) -> String {
    let seconds = (ms.max(0) + 500) / 1000;
    format!("{} min {}sec.", seconds / 60, seconds % 60)
}

/// `1 combat`, `3 combats`.
pub fn fight_count(count: usize) -> String {
    if count == 1 {
        "1 combat".to_string()
    } else {
        format!("{count} combats")
    }
}

/// `1 tour`, `N tours`.
fn turn_count(count: i64) -> String {
    if count == 1 {
        "1 tour".to_string()
    } else {
        format!("{count} tours")
    }
}

/// La grandeur mesurée dans le détail d'un combat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Metric {
    #[default]
    Damage,
    Armor,
    Heal,
}

impl Metric {
    fn of(self, participant: &ParticipantRow) -> i64 {
        match self {
            Metric::Damage => participant.damage,
            Metric::Armor => participant.armor,
            Metric::Heal => participant.heal,
        }
    }

    fn column(self) -> SpellColumn {
        match self {
            Metric::Damage => SpellColumn::Damage,
            Metric::Armor => SpellColumn::Armor,
            Metric::Heal => SpellColumn::Heal,
        }
    }
}

/// Ce que montre le détail d'un combat déplié : le combat entier ou un seul tour
/// (`DamageViewMode` du site, switch « Cumulé » / « Tour »).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    Cumulative,
    Turn,
}

/// Les sorts de tous les combattants d'un combat pour une grandeur : `(nom, instance, sorts)`.
type FightSpells = Vec<(String, i64, Vec<SpellLine>)>;

/// En vue « Tour » : la valeur et les sorts de chaque combattant, clé `(nom, instance)`.
type TurnRows = HashMap<(String, i64), (i64, Vec<SpellLine>)>;

/// Les sorts d'un combattant restreints à un tour (`rowForTurn` du site) : seuls ceux qui ont
/// compté ce tour-là, avec le total et les éléments du tour, du plus fort au plus faible.
pub fn spells_for_turn(spells: &[SpellLine], turn: i64) -> Vec<SpellLine> {
    let mut lines: Vec<SpellLine> = spells
        .iter()
        .filter_map(|spell| {
            let at = spell
                .by_turn
                .iter()
                .find(|at| at.turn == turn && at.total != 0)?;
            Some(SpellLine {
                spell: spell.spell.clone(),
                total: at.total,
                by_element: at.by_element.clone(),
                by_turn: Vec::new(),
            })
        })
        .collect();
    lines.sort_by_key(|spell| std::cmp::Reverse(spell.total));
    lines
}

/// Un combattant d'un combat : `(id du combat, nom, rang de l'instance)`.
pub type ParticipantKey = (i64, String, i64);

fn participant_key(fight_id: i64, participant: &ParticipantRow) -> ParticipantKey {
    (
        fight_id,
        participant.name.clone(),
        participant.instance_index,
    )
}

/// Ce qui est déplié dans les combats, et les sorts déjà lus.
#[derive(Default)]
pub struct DetailState {
    /// Combats dépliés.
    pub expanded: HashSet<i64>,
    /// Grandeur choisie pour chaque combat déplié.
    pub metric: HashMap<i64, Metric>,
    /// Combattants dépliés (leurs sorts affichés).
    pub open_participants: HashSet<ParticipantKey>,
    /// Sorts lus, par combattant et grandeur — vidé quand la base change.
    pub spells: HashMap<(ParticipantKey, Metric), Vec<SpellLine>>,
    /// Vue « Cumulé » / « Tour » de chaque combat déplié.
    pub view: HashMap<i64, ViewMode>,
    /// Tour affiché en vue « Tour » (par défaut le dernier).
    pub turn: HashMap<i64, i64>,
    /// Sorts de tout un combat, lus pour la vue « Tour » — vidé quand la base change.
    pub fight_spells: HashMap<(i64, Metric), FightSpells>,
    /// Combats dont « Informations de combat » est replié (ouvert par défaut, comme sur le site).
    pub collapsed_info: HashSet<i64>,
    /// Combats dont le Butin est replié.
    pub collapsed_loot: HashSet<i64>,
    /// Combats dont l'Expérience est repliée.
    pub collapsed_xp: HashSet<i64>,
    /// Recherche et tri du butin, partagés par tous les combats dépliés.
    pub loot: LootFilter,
    /// L'état des trois sections appliqué à un combat qu'on déplie : le dernier choisi.
    pub section_defaults: SectionDefaults,
    /// Vrai : [`Self::section_defaults`] est relu et enregistré sur le disque (fenêtre réelle ;
    /// faux dans le harnais de rendu, qui doit rester reproductible).
    pub persist_section_defaults: bool,
}

/// Une section repliable du détail d'un combat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Info,
    Loot,
    Xp,
}

/// **Les sections repliées par défaut** (2026-11-30, demande utilisateur) : replier ou déplier
/// « Informations de combat », « Butin » ou « Expérience » d'un combat devient l'état de cette
/// section pour les **prochains** combats dépliés — ceux déjà ouverts ne bougent pas. Retrouvé
/// d'une ouverture de la fenêtre à l'autre (`historique-sections.json`, à côté du placement de
/// la fenêtre, pour la même raison : un processus à part).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SectionDefaults {
    pub info_collapsed: bool,
    pub loot_collapsed: bool,
    pub xp_collapsed: bool,
}

impl SectionDefaults {
    fn path() -> Option<std::path::PathBuf> {
        crate::config::project_dirs().map(|dirs| dirs.config_dir().join("historique-sections.json"))
    }

    /// Les derniers états enregistrés ; tout déplié sans fichier lisible.
    pub fn load() -> Self {
        Self::path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Best-effort : un échec est journalisé, rien de plus.
    fn save(&self) {
        let Some(path) = Self::path() else {
            return;
        };
        let result = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                let text = serde_json::to_string(self).map_err(std::io::Error::other)?;
                std::fs::write(&path, text)
            });
        if let Err(err) = result {
            tracing::warn!(%err, "historique : état des sections non enregistré");
        }
    }
}

impl DetailState {
    fn collapsed_set(&mut self, section: Section) -> &mut HashSet<i64> {
        match section {
            Section::Info => &mut self.collapsed_info,
            Section::Loot => &mut self.collapsed_loot,
            Section::Xp => &mut self.collapsed_xp,
        }
    }

    /// Replie ou déplie `section` du combat `fight_id`, et en fait l'état par défaut des
    /// prochains combats dépliés.
    fn toggle_section(&mut self, section: Section, fight_id: i64) {
        let set = self.collapsed_set(section);
        let collapsed = if set.remove(&fight_id) {
            false
        } else {
            set.insert(fight_id);
            true
        };
        let defaults = &mut self.section_defaults;
        match section {
            Section::Info => defaults.info_collapsed = collapsed,
            Section::Loot => defaults.loot_collapsed = collapsed,
            Section::Xp => defaults.xp_collapsed = collapsed,
        }
        if self.persist_section_defaults {
            self.section_defaults.save();
        }
    }

    /// Un combat qu'on déplie prend l'état par défaut de chaque section.
    fn apply_section_defaults(&mut self, fight_id: i64) {
        let defaults = self.section_defaults;
        for (section, collapsed) in [
            (Section::Info, defaults.info_collapsed),
            (Section::Loot, defaults.loot_collapsed),
            (Section::Xp, defaults.xp_collapsed),
        ] {
            let set = self.collapsed_set(section);
            if collapsed {
                set.insert(fight_id);
            } else {
                set.remove(&fight_id);
            }
        }
    }
}

/// Recherche et tri d'une liste d'objets (`lootSearch`, `lootSort`, `lootSortReverse` du site).
#[derive(Debug, Default)]
pub struct LootFilter {
    pub query: String,
    pub sort: LootSort,
    /// Sens inversé (reclic sur le tri actif, `nextLootSortState` du site).
    pub reverse: bool,
}

impl LootFilter {
    /// Les lignes qui passent la recherche, dans l'ordre choisi.
    pub fn apply<'a>(&self, loot: &'a [ItemLine], catalog: &CatalogIndex) -> Vec<&'a ItemLine> {
        let query = normalize_wakfu_name(self.query.trim());
        let mut lines = sorted_loot(loot, &query, self.sort, catalog);
        if self.reverse {
            lines.reverse();
        }
        lines
    }
}

/// Le tri du butin d'un combat (`LootSort` du site).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LootSort {
    /// Ordre alphabétique — le défaut du site.
    #[default]
    Name,
    /// Plus grosse quantité d'abord.
    Quantity,
    /// Plus rare d'abord, puis par nom.
    Rarity,
}

/// Rang de tri d'une rareté (`RARITY_SORT_ORDER` du site) : ancienne 0 … relique 7.
fn rarity_rank(rarity: WakfuRarity) -> u8 {
    match rarity {
        WakfuRarity::Old => 0,
        WakfuRarity::Common => 1,
        WakfuRarity::Rare => 2,
        WakfuRarity::Mythical => 3,
        WakfuRarity::Legendary => 4,
        WakfuRarity::Memory => 5,
        WakfuRarity::Epic => 6,
        WakfuRarity::Relic => 7,
    }
}

/// Le butin filtré par `query` (déjà normalisée) et trié (`sortLootRows` du site).
pub fn sorted_loot<'a>(
    loot: &'a [ItemLine],
    query: &str,
    sort: LootSort,
    catalog: &CatalogIndex,
) -> Vec<&'a ItemLine> {
    let mut lines: Vec<(String, &ItemLine)> = loot
        .iter()
        .map(|line| (items::item_name(line, catalog), line))
        .filter(|(name, _)| query.is_empty() || normalize_wakfu_name(name).contains(query))
        .collect();
    let key = |name: &str| normalize_wakfu_name(name);
    match sort {
        LootSort::Name => lines.sort_by_cached_key(|(name, _)| key(name)),
        LootSort::Quantity => lines.sort_by_key(|(_, line)| std::cmp::Reverse(line.quantity)),
        LootSort::Rarity => lines.sort_by_cached_key(|(name, line)| {
            (
                std::cmp::Reverse(rarity_rank(catalog.find_item_rarity(name, line.item_id))),
                key(name),
            )
        }),
    }
    lines.into_iter().map(|(_, line)| line).collect()
}

/// État de la vue.
#[derive(Default)]
pub struct CombatsState {
    pub list: ListState<FightRow>,
    /// Regroupement choisi.
    pub mode: GroupMode,
    /// Groupes repliés (clé : [`FightGroup::key`]).
    pub collapsed_groups: HashSet<String>,
    /// Combats et combattants dépliés.
    pub detail: DetailState,
    /// Runs de donjon dépliés (clé : [`Entry::key`]).
    pub expanded_runs: HashSet<i64>,
}

const SUMMARY_HEIGHT: f32 = 44.0;
/// Le switch de tri du butin (`.loot-sort-switch` du site : 78 × 32, libellés 0,62 rem).
const LOOT_SWITCH_WIDTH: f32 = 96.0;
const LOOT_SWITCH_TEXT: f32 = 11.0;
/// Groupe déplié (2026-11-30, variante « B retouchée » validée sur maquette) : la ligne de tête
/// teintée, et un liseré en haut et sur les deux côtés — épais à gauche, sans bord du bas. Or pour
/// un run de donjon (la couleur de son nom), bleu acier pour un combat seul. Les combats d'un run
/// ne sont plus décalés vers la droite : le liseré dit à quoi ils appartiennent.
const RUN_FRAME: Color32 = Color32::from_rgb(0xE9, 0xC4, 0x6F);
const SOLO_FRAME: Color32 = Color32::from_rgb(0x7D, 0xB4, 0xE8);
/// Épaisseur du liseré gauche.
const FRAME_LEFT: f32 = 3.0;
/// Le filet entre deux combats d'un run déplié — gris : le bleu jurait avec l'or.
const RUN_SEPARATOR: Color32 = Color32::from_rgb(0x7A, 0x80, 0x88);
/// Rayon des coins du haut du liseré.
const FRAME_RADIUS: u8 = 6;

/// Le cadre d'un groupe déplié, peint autour de ce qui est dessiné entre [`GroupFrame::begin`] et
/// [`GroupFrame::end`] : les fonds sont réservés avant le contenu (dessous), le liseré peint après.
struct GroupFrame {
    top: f32,
    background: egui::layers::ShapeIdx,
    header: egui::layers::ShapeIdx,
}

impl GroupFrame {
    fn begin(ui: &mut Ui) -> Self {
        ui.add_space(4.0);
        Self {
            top: ui.cursor().top(),
            background: ui.painter().add(egui::Shape::Noop),
            header: ui.painter().add(egui::Shape::Noop),
        }
    }

    fn end(self, ui: &mut Ui, width: f32, color: Color32) {
        let left = ui.max_rect().left();
        let rect = Rect::from_min_max(
            egui::pos2(left, self.top),
            egui::pos2(left + width, ui.cursor().top()),
        );
        let top_radius = egui::CornerRadius {
            nw: FRAME_RADIUS,
            ne: FRAME_RADIUS,
            sw: 0,
            se: 0,
        };
        let painter = ui.painter();
        painter.set(
            self.background,
            egui::Shape::rect_filled(rect, top_radius, color.gamma_multiply(0.03)),
        );
        let header = Rect::from_min_size(rect.min, egui::vec2(width, SUMMARY_HEIGHT));
        painter.set(
            self.header,
            egui::Shape::rect_filled(header, top_radius, color.gamma_multiply(0.17)),
        );
        // Le liseré : haut et côtés, coins du haut arrondis, rien en bas.
        let r = f32::from(FRAME_RADIUS);
        let (x0, x1) = (rect.left() + 0.5, rect.right() - 0.5);
        let (y0, y1) = (rect.top() + 0.5, rect.bottom());
        let mut points = vec![egui::pos2(x0, y1)];
        let mut arc = |center: egui::Pos2, from: f32, to: f32| {
            for step in 0..=6 {
                let angle = from + (to - from) * step as f32 / 6.0;
                points.push(center + r * egui::vec2(angle.cos(), angle.sin()));
            }
        };
        use std::f32::consts::{FRAC_PI_2, PI};
        arc(egui::pos2(x0 + r, y0 + r), PI, PI + FRAC_PI_2);
        arc(egui::pos2(x1 - r, y0 + r), -FRAC_PI_2, 0.0);
        points.push(egui::pos2(x1, y1));
        painter.add(egui::Shape::line(
            points,
            egui::Stroke::new(1.0, color.gamma_multiply(0.75)),
        ));
        painter.rect_filled(
            Rect::from_min_max(
                egui::pos2(rect.left(), rect.top() + r),
                egui::pos2(rect.left() + FRAME_LEFT, rect.bottom()),
            ),
            0.0,
            color,
        );
        ui.add_space(4.0);
    }
}
/// La vignette d'une ligne de groupe (`.fight-group-image`, 18 px sur le site) : élargie au format
/// des illustrations de donjon (2 : 1), trop petites à 18 px dans la fenêtre (2026-11-28).
const GROUP_IMAGE: egui::Vec2 = egui::vec2(48.0, 24.0);
/// Ligne d'un groupe (`.fight-group-row` : `padding: 8px 15px`), son fond, son survol, son filet
/// et le corps de son libellé (0,72 rem à l'échelle).
const GROUP_ROW_HEIGHT: f32 = 32.0;
const GROUP_ROW_FILL: Color32 = Color32::from_rgb(0x18, 0x18, 0x18);
const GROUP_ROW_HOVER: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);
const GROUP_ROW_BORDER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
const GROUP_LABEL_TEXT: f32 = 12.5;
/// La place de l'illustration d'une ligne de résumé : au format d'une illustration de donjon
/// (2 : 1, 391 × 194), une icône carrée y est centrée. 28 px de côté jusqu'au 2026-11-28 : un
/// donjon y était plus petit qu'un monstre.
const IMAGE_SIZE: egui::Vec2 = egui::vec2(72.0, 36.0);
/// Côté du bouton « Tout replier » / « Tout déplier ».
const TOGGLE_ALL_SIZE: f32 = super::CONTROL_HEIGHT;
const MODE_SWITCH_WIDTH: f32 = 320.0;
/// Switch « Cumulé » / « Tour ».
const VIEW_SWITCH_WIDTH: f32 = 150.0;
/// Écart entre le switch de vue et le compteur de tours.
const TURN_GAP: f32 = 12.0;
/// Hauteur de l'en-tête « Informations de combat » (il porte les switches).
const INFO_HEADER_HEIGHT: f32 = 40.0;
/// L'air sous une section ouverte du détail, avant la section suivante.
const SECTION_GAP: f32 = 8.0;
/// Côté des médaillons d'en-tête.
const SECTION_ICON: f32 = 20.0;

/// Le message d'une colonne sans combattant (`emptyMessageKey` du site, combat terminé).
fn empty_message(metric: Metric, ally: bool) -> &'static str {
    match (metric, ally) {
        (Metric::Damage, true) => "Aucun personnage n'a infligé de dégâts.",
        (Metric::Damage, false) => "Aucun ennemi n'a infligé de dégâts.",
        (Metric::Armor, true) => "Aucun personnage n'a donné d'armure.",
        (Metric::Armor, false) => "Aucun ennemi n'a donné d'armure.",
        (Metric::Heal, true) => "Aucun personnage n'a soigné.",
        (Metric::Heal, false) => "Aucun ennemi n'a soigné.",
    }
}

/// Le statut d'un combattant qui ne finit pas le combat debout.
#[derive(Clone, Copy)]
enum Status {
    Ko,
    Fled,
}

/// Peint le pictogramme d'un statut dans `rect` (16 × 16) : la tête de mort du site
/// (`app-ko-icon`, tracé repris de son SVG 24 × 24) ou une flèche de sortie pour la fuite.
fn paint_status(painter: &egui::Painter, rect: Rect, status: Status) {
    let scale = rect.width() / 24.0;
    let at = |x: f32, y: f32| rect.min + egui::vec2(x * scale, y * scale);
    match status {
        Status::Ko => {
            let color = LOST;
            let stroke = egui::Stroke::new(1.4, color);
            let outline = [
                (5.0, 11.0),
                (5.6, 7.6),
                (7.6, 4.9),
                (12.0, 3.5),
                (16.4, 4.9),
                (18.4, 7.6),
                (19.0, 11.0),
                (18.2, 14.3),
                (16.0, 17.0),
                (16.0, 19.3),
                (15.0, 20.3),
                (9.0, 20.3),
                (8.0, 19.3),
                (8.0, 17.0),
                (5.8, 14.3),
            ]
            .map(|(x, y)| at(x, y));
            painter.add(egui::Shape::closed_line(outline.to_vec(), stroke));
            painter.circle_filled(at(9.3, 11.0), 1.4 * scale, color);
            painter.circle_filled(at(14.7, 11.0), 1.4 * scale, color);
            painter.line_segment([at(9.5, 18.7), at(14.5, 18.7)], stroke);
        }
        Status::Fled => {
            let color = Color32::from_rgb(0xE0, 0xA3, 0x5A);
            let stroke = egui::Stroke::new(1.6, color);
            // Un cadre de porte ouvert à droite, et la flèche qui en sort.
            painter.add(egui::Shape::line(
                vec![at(13.0, 4.0), at(5.0, 4.0), at(5.0, 20.0), at(13.0, 20.0)],
                stroke,
            ));
            painter.line_segment([at(9.0, 12.0), at(21.0, 12.0)], stroke);
            painter.add(egui::Shape::line(
                vec![at(17.0, 8.0), at(21.0, 12.0), at(17.0, 16.0)],
                stroke,
            ));
        }
    }
}
/// Victoire / défaite (`.fight-badge.won`, `.lost`).
const WON: Color32 = items::GAIN;
const LOST: Color32 = items::LOSS;
/// Abandon déduit (`overlay_history::read::FightRow::abandoned`) : ni gain ni perte, gris neutre.
const ABANDONED: Color32 = Color32::from_rgb(0x9A, 0x9A, 0x9A);
const DETAIL_FILL: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 70);
const BAR_TRACK: Color32 = Color32::from_rgba_premultiplied(14, 14, 14, 14);
const ALLY_BAR: Color32 = Color32::from_rgb(0x3E, 0x9B, 0xD6);
const ENEMY_BAR: Color32 = Color32::from_rgb(0xC9, 0x52, 0x4A);
/// Pas d'une ligne de combattant (la ligne peinte fait 4 px de moins). 28 jusqu'au 2026-11-30,
/// relevé avec les icônes, trop petites à 20 px pour distinguer classes et monstres.
const PARTICIPANT_ROW: f32 = 34.0;
/// Côté du portrait ou de l'icône d'un combattant (colonnes et section Expérience).
const PARTICIPANT_ICON: f32 = 28.0;
/// Une ligne de sort sous un combattant déplié.
const SPELL_ROW: f32 = 22.0;
/// Côté de l'icône d'un sort.
const SPELL_ICON: f32 = 18.0;
/// Couleurs des éléments (`--dmg-*`, thème sombre du site).
fn element_color(element: &str) -> Color32 {
    match element {
        "Feu" => Color32::from_rgb(0xE9, 0x78, 0x2D),
        "Air" => Color32::from_rgb(0xD6, 0x9D, 0xFC),
        "Terre" => Color32::from_rgb(0x1B, 0x80, 0x45),
        "Eau" => Color32::from_rgb(0x00, 0xE1, 0xFF),
        "Lumière" => Color32::from_rgb(0xFF, 0xD7, 0x00),
        "Stasis" => Color32::from_rgb(0xCF, 0x9F, 0xFF),
        "Neutre" => Color32::from_rgb(0xCF, 0xCF, 0xCF),
        _ => Color32::from_rgb(0x99, 0x99, 0x99),
    }
}
const LOOT_ROW: CompactRow = CompactRow {
    height: 26.0,
    pad_x: 6.0,
    gap: 6.0,
    font_size: 13.0,
};

pub fn show(
    ui: &mut Ui,
    zones: &design::PanelZones,
    state: &mut CombatsState,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) {
    state.list.load(ctx.store, HistoryStore::fights, "combats");
    let CombatsState {
        list,
        mode,
        collapsed_groups,
        detail,
        expanded_runs,
    } = state;
    let ListState {
        query: search,
        rows,
        pager,
        ..
    } = list;
    let rows = rows.as_deref().unwrap_or_default();
    let times: Vec<i64> = rows.iter().map(|row| row.started_at).collect();
    let shown = pager.visible(&times, false);
    let query = normalize_wakfu_name(search.trim());
    let visible: Vec<&FightRow> = rows[..shown].iter().collect();
    let all_entries = entries(&visible);
    let kept: Vec<&Entry> = all_entries
        .iter()
        .filter(|entry| {
            entry
                .fights()
                .iter()
                .any(|fight| matches(fight, &query, ctx.catalog))
        })
        .collect();
    let groups = match mode {
        GroupMode::Day => day_groups(&kept, ctx.today),
        GroupMode::Type => type_groups(&kept, ctx.catalog, ctx.dungeons),
    };

    // Recherche, regroupement (pictogramme + libellé), puis le bouton « Tout replier » /
    // « Tout déplier » aux deux chevrons (`fight-group-controls` du site).
    ui.horizontal(|ui| {
        let gap = ui.spacing().item_spacing.x;
        ui.add(
            super::search_field(search, "Rechercher un ennemi, un allié, un objet...")
                .clearable(true)
                .width(zones.inner.width() - MODE_SWITCH_WIDTH - TOGGLE_ALL_SIZE - 2.0 * gap)
                .log_name("historique.combats.recherche"),
        );
        ui.add(
            super::switch(mode)
                .slot(GroupMode::Day, "Jour")
                .icon_beside_label(design::DsIcon::CalendarLine)
                .slot(GroupMode::Type, "Donjons & familles")
                .icon_beside_label(design::DsIcon::Dungeon)
                .width(MODE_SWITCH_WIDTH)
                .log_name("historique.combats.regroupement"),
        );
        let any_open = groups
            .iter()
            .any(|group| !collapsed_groups.contains(&group.key));
        if !groups.is_empty() && items::toggle_all_button(ui, any_open, "historique.combats.tout") {
            if any_open {
                // Replier referme aussi les combats et les runs dépliés (`toggleAllGroups` du
                // site) ; déplier ne rouvre que les groupes.
                collapsed_groups.extend(groups.iter().map(|group| group.key.clone()));
                detail.expanded.clear();
                expanded_runs.clear();
            } else {
                for group in &groups {
                    collapsed_groups.remove(&group.key);
                }
            }
        }
    });
    ui.add_space(8.0);

    let footer = pager.footer(ui, zones, &times, shown, "historique.combats");
    let zones = footer.as_ref().unwrap_or(zones);
    zones.scroll_area(ui, "historique-combats", |ui, width| {
        if rows.is_empty() {
            ui.add(
                design::label("Aucun combat détecté pour le moment.").color(tokens::TEXT_DISABLED),
            );
        } else if groups.is_empty() {
            ui.add(
                design::label("Aucun combat ne correspond à cette recherche.")
                    .color(tokens::TEXT_DISABLED),
            );
        }
        for group in &groups {
            if let Some(section) = &group.section {
                section_header(ui, width, section);
            }
            let collapsed = collapsed_groups.contains(&group.key);
            if group_row(ui, width, group, !collapsed, ctx, textures)
                && !collapsed_groups.remove(&group.key)
            {
                collapsed_groups.insert(group.key.clone());
            }
            if collapsed {
                continue;
            }
            for entry in &group.entries {
                match entry {
                    Entry::Single(fight) => {
                        let frame = detail
                            .expanded
                            .contains(&fight.id)
                            .then(|| GroupFrame::begin(ui));
                        fight_block(ui, width, fight, false, detail, ctx, textures);
                        if let Some(frame) = frame {
                            frame.end(ui, width, SOLO_FRAME);
                        }
                    }
                    Entry::Run { dungeon_id, fights } => {
                        let key = entry.key();
                        let open = expanded_runs.contains(&key);
                        let frame = open.then(|| GroupFrame::begin(ui));
                        if run_summary(ui, width, *dungeon_id, fights, open, ctx, textures) {
                            if open {
                                expanded_runs.remove(&key);
                            } else {
                                expanded_runs.insert(key);
                            }
                        }
                        if open {
                            for (index, fight) in fights.iter().enumerate() {
                                // Un filet gris au-dessus de chaque combat après le premier : ils
                                // se séparent sans un cadre chacun (2026-11-30).
                                if index > 0 {
                                    let y = ui.cursor().top() + 0.5;
                                    let left = ui.max_rect().left();
                                    ui.painter().hline(
                                        left + FRAME_LEFT..=left + width - 1.0,
                                        y,
                                        egui::Stroke::new(1.0, RUN_SEPARATOR),
                                    );
                                }
                                fight_block(ui, width, fight, true, detail, ctx, textures);
                            }
                        }
                        if let Some(frame) = frame {
                            frame.end(ui, width, RUN_FRAME);
                        }
                    }
                }
            }
            ui.add_space(6.0);
        }
    });
}

/// La ligne d'un groupe (`fight-group-row` du site) : chevron à gauche, vignette, libellé, puis le
/// nombre à droite. Rend `true` au clic.
fn group_row(
    ui: &mut Ui,
    width: f32,
    group: &FightGroup,
    open: bool,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, GROUP_ROW_HEIGHT), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter_at(rect);
    // `.fight-group-row` : fond `--surface-well`, `--surface-raised` au survol, filet du bas.
    let fill = if response.hovered() {
        GROUP_ROW_HOVER
    } else {
        GROUP_ROW_FILL
    };
    painter.rect_filled(rect, 0.0, fill);
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(1.0, GROUP_ROW_BORDER),
    );
    // Chevron gris, bleu une fois déplié (`.fight-group-caret.expanded`).
    let caret = if open {
        tokens::OVERLAY_ACCENT
    } else {
        tokens::OVERLAY_TEXT_MUTED
    };
    super::paint_caret(
        ui,
        &painter,
        egui::pos2(rect.left() + 15.0 + 5.0, rect.center().y),
        open,
        caret,
    );
    let mut left = rect.left() + 15.0 + 18.0;
    if let Some(image) = &group.image {
        let image_rect = Rect::from_min_size(
            egui::pos2(left, rect.center().y - GROUP_IMAGE.y / 2.0),
            GROUP_IMAGE,
        );
        super::paint_remote_icon(ui, &painter, image_rect, image, ctx.remote_icons, textures);
        left = image_rect.right() + 8.0;
    }
    // Libellé en petites capitales grises, espacées (`.fight-group-label`).
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &group.label.to_uppercase(),
        0.0,
        egui::TextFormat {
            font_id: text::label_font(ui.ctx(), GROUP_LABEL_TEXT),
            color: tokens::OVERLAY_TEXT_MUTED,
            extra_letter_spacing: 0.5,
            ..Default::default()
        },
    );
    let galley = painter.layout_job(job);
    painter.galley(
        egui::pos2(left, rect.center().y - galley.size().y / 2.0),
        galley,
        tokens::OVERLAY_TEXT_MUTED,
    );
    super::paint_pill(
        ui,
        &painter,
        egui::pos2(rect.right() - 15.0, rect.center().y),
        &group.count,
    );
    if response.clicked() {
        tracing::info!(
            ">>> clic historique.combats.groupe {} ({})",
            group.label,
            if open { "replié" } else { "déplié" }
        );
    }
    response.clicked()
}

/// Titre d'une section du regroupement « Donjons & familles » (non cliquable).
fn section_header(ui: &mut Ui, width: f32, title: &str) {
    ui.add_space(6.0);
    let (row, _) = ui.allocate_exact_size(egui::vec2(width, 24.0), Sense::hover());
    ui.painter_at(row).text(
        egui::pos2(row.left() + 4.0, row.center().y),
        Align2::LEFT_CENTER,
        title.to_uppercase(),
        text::label_strong_font(ui.ctx(), 12.0),
        tokens::OVERLAY_TEXT_MUTED,
    );
}

/// Un combat : son résumé, et son détail s'il est déplié.
#[allow(clippy::too_many_arguments)]
fn fight_block(
    ui: &mut Ui,
    width: f32,
    fight: &FightRow,
    in_run: bool,
    detail: &mut DetailState,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) {
    let open = detail.expanded.contains(&fight.id);
    if fight_summary(ui, width, fight, in_run, open, ctx, textures) {
        if open {
            detail.expanded.remove(&fight.id);
        } else {
            detail.expanded.insert(fight.id);
            detail.apply_section_defaults(fight.id);
        }
    }
    if open {
        fight_detail(ui, width, fight, detail, ctx, textures);
    }
}

/// Le cadre commun d'une ligne de résumé : fond au survol, horloge, illustration. Rend le rectangle,
/// le bord droit de l'illustration et le clic.
#[allow(clippy::too_many_arguments)]
fn summary_frame(
    ui: &mut Ui,
    width: f32,
    indent: f32,
    started_at: i64,
    icon: Option<IconRef>,
    stone: Option<i64>,
    tooltip: Option<String>,
    id: egui::Id,
    delete: impl FnOnce() -> suppression::PendingDelete,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) -> (Rect, f32, egui::Response) {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, SUMMARY_HEIGHT), Sense::click());
    let painter = ui.painter_at(rect);
    if response.hovered() {
        painter.rect_filled(
            rect,
            4.0,
            Color32::from_rgba_unmultiplied(255, 255, 255, 10),
        );
    }
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(1.0, Color32::from_rgba_premultiplied(0, 0, 0, 70)),
    );
    let left = rect.left() + 12.0 + indent;
    // Mode suppression : la corbeille devant l'horloge, qui se décale d'autant.
    suppression::trash(
        ui,
        egui::pos2(left + 8.0, rect.center().y),
        id.with("suppression"),
        delete,
    );
    let left = left + suppression::gutter(ui.ctx());
    items::entry_clock(ui, egui::pos2(left + 8.0, rect.center().y), started_at, id);
    let image = Rect::from_center_size(
        egui::pos2(left + 26.0 + IMAGE_SIZE.x / 2.0, rect.center().y),
        IMAGE_SIZE,
    );
    let mut drawn = image;
    if let Some(icon) = &icon {
        if let Some(rect) =
            super::paint_remote_icon(ui, &painter, image, icon, ctx.remote_icons, textures)
        {
            drawn = rect;
        }
        if let Some(tooltip) = tooltip {
            ui.interact(image, id.with("illustration"), Sense::hover())
                .on_hover_text(tooltip);
        }
    }
    // La pierre du donjon, obtenue : en badge sur le coin haut droit de l'image peinte — pas de
    // sa place, plus large qu'une icône carrée (`.dungeon-stone-badge` du site : 16 px, décalé de
    // 4 px vers le haut et la droite, ombre).
    if let Some(stone) = stone.and_then(|id| ctx.catalog.find_item_icon("", Some(id))) {
        let badge = Rect::from_min_size(
            egui::pos2(
                drawn.right() + 4.0 - STONE_BADGE,
                (drawn.top() - 4.0).max(rect.top()),
            ),
            egui::vec2(STONE_BADGE, STONE_BADGE),
        );
        painter.circle_filled(
            badge.center() + egui::vec2(0.0, 1.0),
            STONE_BADGE / 2.0,
            Color32::from_black_alpha(110),
        );
        super::paint_remote_icon(ui, &painter, badge, &stone, ctx.remote_icons, textures);
    }
    (rect, image.right(), response)
}

/// Côté du badge de pierre.
const STONE_BADGE: f32 = 16.0;

/// La pierre du donjon de `fight` si elle est dans son butin (`fightStoneItemId` du site).
fn stone_in_loot(
    fight: &FightRow,
    dungeon_id: Option<i64>,
    ctx: &HistoryContext<'_>,
) -> Option<i64> {
    let dungeon = ctx.dungeons.find_by_id(dungeon_id?)?;
    let stone = super::recap::stone_for_type(dungeon.dungeon_type)?;
    fight
        .loot
        .iter()
        .any(|line| line.item_id == Some(stone))
        .then_some(stone)
}

fn paint_caret(ui: &Ui, painter: &egui::Painter, rect: Rect, open: bool) {
    super::paint_caret(
        ui,
        painter,
        egui::pos2(rect.right() - 16.0, rect.center().y),
        open,
        tokens::TEXT_GOLD,
    );
}

/// Résumé d'un combat : heure, illustration, Victoire / Défaite, `N tours - durée` en pastille. Rend `true`
/// au clic.
fn fight_summary(
    ui: &mut Ui,
    width: f32,
    fight: &FightRow,
    in_run: bool,
    open: bool,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) -> bool {
    let face = illustration(fight, ctx.catalog, ctx.dungeons);
    // Un combat de donjon hors run (Super-Vilains : chaque combat est un donjon entier) porte
    // l'illustration du donjon, comme l'en-tête d'un run ; sinon le visage de son ennemi.
    let dungeon_picture = if in_run {
        None
    } else {
        fight
            .dungeon_id
            .and_then(|id| ctx.dungeons.find_by_id(id))
            .and_then(|d| d.picture.clone())
    };
    let icon = dungeon_picture
        .or_else(|| face.and_then(|p| ctx.catalog.find_monster_icon(&p.name, p.monster_id)));
    // Le combat de boss d'un run déplié ne porte pas le badge : l'en-tête du run l'a déjà.
    let stone = if in_run && fight.dungeon_id.is_some() {
        None
    } else {
        stone_in_loot(fight, fight.dungeon_id, ctx)
    };
    let (rect, image_right, response) = summary_frame(
        ui,
        width,
        0.0,
        fight.started_at,
        icon,
        stone,
        face.map(|p| p.name.clone()),
        ui.id().with(("combat-horloge", fight.id)),
        || suppression::PendingDelete {
            kind: EntryKind::Fight,
            ids: vec![fight.id],
            question: "Supprimer ce combat de l'historique ?".to_string(),
        },
        ctx,
        textures,
    );
    let painter = ui.painter_at(rect);
    let (label, color) = if fight.abandoned {
        ("Abandon", ABANDONED)
    } else if fight.won {
        ("Victoire", WON)
    } else {
        ("Défaite", LOST)
    };
    let font = text::label_strong_font(ui.ctx(), 12.0);
    let galley = painter.layout_no_wrap(label.to_string(), font, color);
    let badge = Rect::from_min_size(
        egui::pos2(image_right + 12.0, rect.center().y - 11.0),
        egui::vec2(galley.size().x + 16.0, 22.0),
    );
    painter.rect_filled(badge, 11.0, color.gamma_multiply(0.18));
    painter.rect_stroke(
        badge,
        11.0,
        egui::Stroke::new(1.0, color.gamma_multiply(0.7)),
        egui::StrokeKind::Inside,
    );
    painter.galley(badge.center() - galley.size() / 2.0, galley, color);
    // `N tours - durée` en pastille avant le chevron, comme la durée d'un run.
    super::paint_pill(
        ui,
        &painter,
        egui::pos2(rect.right() - 32.0, rect.center().y),
        &format!(
            "{} - {}",
            turn_count(fight.turns),
            duration(fight.duration_ms.unwrap_or(0))
        ),
    );
    paint_caret(ui, &painter, rect, open);
    response.clicked()
}

/// Résumé d'un run de donjon : heure, illustration du boss, nom du donjon, `N combats - durée`.
fn run_summary(
    ui: &mut Ui,
    width: f32,
    dungeon_id: Option<i64>,
    fights: &[&FightRow],
    open: bool,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) -> bool {
    let representative = fights[0];
    let boss = fights
        .iter()
        .find(|fight| fight.dungeon_id.is_some())
        .copied()
        .unwrap_or(representative);
    // L'illustration du donjon (`entry.dungeon.pictureUrl` du site), sinon son boss.
    let dungeon = dungeon_id.and_then(|id| ctx.dungeons.find_by_id(id));
    let icon = dungeon.and_then(|d| d.picture.clone()).or_else(|| {
        illustration(boss, ctx.catalog, ctx.dungeons)
            .and_then(|p| ctx.catalog.find_monster_icon(&p.name, p.monster_id))
    });
    // La pierre du run s'apprécie sur le butin de la dernière tentative de boss
    // (`dungeonRunStoneItemId` : `entry.representative`).
    let last_boss = fights
        .iter()
        .filter(|fight| fight.dungeon_id.is_some())
        .max_by_key(|fight| fight.started_at)
        .copied()
        .unwrap_or(representative);
    let stone = stone_in_loot(last_boss, dungeon_id, ctx);
    let (rect, image_right, response) = summary_frame(
        ui,
        width,
        0.0,
        representative.started_at,
        icon,
        stone,
        dungeon.map(|d| d.fr.clone()),
        ui.id().with(("run-horloge", representative.id)),
        || suppression::PendingDelete {
            kind: EntryKind::Fight,
            ids: fights.iter().map(|fight| fight.id).collect(),
            question: format!(
                "Supprimer ce donjon et ses {} de l'historique ?",
                fight_count(fights.len())
            ),
        },
        ctx,
        textures,
    );
    let painter = ui.painter_at(rect);
    let name = dungeon_id
        .and_then(|id| ctx.dungeons.find_by_id(id))
        .map_or("Donjon", |dungeon| dungeon.fr.as_str());
    // `N combats - durée` en pastille, à droite, juste avant le chevron (`.dungeon-run-meta`).
    let total: i64 = fights.iter().filter_map(|fight| fight.duration_ms).sum();
    let meta = super::paint_pill(
        ui,
        &painter,
        egui::pos2(rect.right() - 32.0, rect.center().y),
        &format!("{} - {}", fight_count(fights.len()), duration(total)),
    );
    let title_rect = Rect::from_min_max(
        egui::pos2(image_right + 12.0, rect.top()),
        egui::pos2(meta.left() - 12.0, rect.bottom()),
    );
    painter.with_clip_rect(title_rect).text(
        title_rect.left_center(),
        Align2::LEFT_CENTER,
        name,
        text::label_strong_font(ui.ctx(), items::FONT_SIZE),
        tokens::TEXT_GOLD,
    );
    paint_caret(ui, &painter, rect, open);
    response.clicked()
}

/// Le détail d'un combat déplié.
fn fight_detail(
    ui: &mut Ui,
    width: f32,
    fight: &FightRow,
    detail: &mut DetailState,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) {
    let inner_width = width - 24.0;
    let frame_top = ui.cursor().top();
    let shape = ui.painter().add(egui::Shape::Noop);
    // Les trois sections se suivent sans écart, collées à la ligne du combat (2026-11-30) : seule
    // une section OUVERTE se termine par un peu d'air (`SECTION_GAP`), qui la sépare de la
    // suivante.
    // « Informations de combat » (`combat-info-toggle` du site) : replie ensemble les switches et
    // les deux colonnes. La vue au centre, la grandeur à droite, avant le chevron.
    let info_open = !detail.collapsed_info.contains(&fight.id);
    let (header, _, clicked) = collapsible_header(
        ui,
        width,
        INFO_HEADER_HEIGHT,
        design::DsIcon::HeaderCombat,
        "Informations de combat",
        info_open,
    );
    if clicked {
        detail.toggle_section(Section::Info, fight.id);
    }
    if info_open {
        header_switches(ui, header, fight, detail);
        ui.add_space(2.0);
        combat_columns(ui, width, inner_width, fight, detail, ctx, textures);
        ui.add_space(SECTION_GAP);
    }
    if fight.won && !fight.abandoned {
        loot_section(ui, width, inner_width, fight, detail, ctx, textures);
    }
    xp_section(ui, width, fight, detail, ctx);
    let frame = Rect::from_min_max(
        egui::pos2(ui.max_rect().left(), frame_top),
        egui::pos2(ui.max_rect().left() + width, ui.cursor().top()),
    );
    ui.painter()
        .set(shape, egui::Shape::rect_filled(frame, 0.0, DETAIL_FILL));
}

/// Les switches de l'en-tête « Informations de combat », posés sur sa ligne : « Cumulé » /
/// « Tour » (et le tour affiché) au centre, la grandeur à droite.
fn header_switches(ui: &mut Ui, header: Rect, fight: &FightRow, detail: &mut DetailState) {
    // Le switch de grandeur du panneau Combat de l'overlay : mêmes pictogrammes, même socle de
    // premier plan, mêmes infobulles (`CombatMetric::tooltip`).
    let metric = detail.metric.entry(fight.id).or_default();
    let metric_switch = design::switch(metric)
        .slot(Metric::Damage, "Dégâts infligés")
        .icon(design::DsIcon::MetricDamage)
        .slot(Metric::Armor, "Armure donnée")
        .icon(design::DsIcon::MetricArmor)
        .slot(Metric::Heal, "Soins prodigués")
        .icon(design::DsIcon::MetricHeal)
        .variant(design::SwitchVariant::FirstPlan)
        .log_name("historique.combats.grandeur");
    let size = metric_switch.desired_size();
    ui.put(
        Rect::from_min_size(
            egui::pos2(
                header.right() - 34.0 - size.x,
                header.center().y - size.y / 2.0,
            ),
            size,
        ),
        metric_switch,
    );
    // « Cumulé » / « Tour » puis, en vue « Tour », le tour affiché (`damage-view-switch`).
    let view = detail.view.entry(fight.id).or_default();
    let turn_mode = *view == ViewMode::Turn;
    let view_switch = super::switch(view)
        .slot(ViewMode::Cumulative, "Cumulé")
        .slot(ViewMode::Turn, "Tour")
        .width(VIEW_SWITCH_WIDTH)
        .log_name("historique.combats.vue");
    let view_size = view_switch.desired_size();
    let last = fight.turns.max(1);
    let turn = detail.turn.entry(fight.id).or_insert(last);
    *turn = (*turn).clamp(1, last);
    let stepper_width = turn_stepper_width(ui, last);
    let group = view_size.x
        + if turn_mode {
            TURN_GAP + stepper_width
        } else {
            0.0
        };
    let mut x = header.center().x - group / 2.0;
    ui.put(
        Rect::from_min_size(
            egui::pos2(x, header.center().y - view_size.y / 2.0),
            view_size,
        ),
        view_switch,
    );
    if turn_mode {
        x += view_size.x + TURN_GAP;
        turn_stepper(
            ui,
            egui::pos2(x, header.center().y),
            turn,
            last,
            ui.id().with(("tour", fight.id)),
        );
    }
}

/// Compteur de tours (`app-stepper` du site) : `‹`, « Tour N » sur fond creux, `›` — pas de saisie.
const STEPPER_HEIGHT: f32 = 28.0;
const STEPPER_BUTTON: f32 = 24.0;
const STEPPER_LABEL_PAD: f32 = 9.0;
const STEPPER_TEXT: f32 = 12.5;
const STEPPER_FILL: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
const STEPPER_WELL: Color32 = Color32::from_rgb(0x18, 0x18, 0x18);
const STEPPER_BORDER: Color32 = Color32::from_rgb(0x4D, 0x4D, 0x4D);

/// Largeur du libellé : celle du plus long (« Tour <dernier> »), pour qu'il ne bouge pas.
fn turn_label_width(ui: &Ui, last: i64) -> f32 {
    ui.painter()
        .layout_no_wrap(
            format!("Tour {last}"),
            text::label_strong_font(ui.ctx(), STEPPER_TEXT),
            Color32::WHITE,
        )
        .size()
        .x
        + 2.0 * STEPPER_LABEL_PAD
}

fn turn_stepper_width(ui: &Ui, last: i64) -> f32 {
    2.0 * STEPPER_BUTTON + turn_label_width(ui, last)
}

/// Le compteur, bord gauche au milieu en `left_center`.
fn turn_stepper(ui: &mut Ui, left_center: egui::Pos2, turn: &mut i64, last: i64, id: egui::Id) {
    let label_width = turn_label_width(ui, last);
    let rect = Rect::from_min_size(
        egui::pos2(left_center.x, left_center.y - STEPPER_HEIGHT / 2.0),
        egui::vec2(2.0 * STEPPER_BUTTON + label_width, STEPPER_HEIGHT),
    );
    let painter = ui.painter_at(rect.expand(1.0));
    painter.rect_filled(rect, 6.0, STEPPER_FILL);
    let label = Rect::from_min_size(
        rect.min + egui::vec2(STEPPER_BUTTON, 0.0),
        egui::vec2(label_width, STEPPER_HEIGHT),
    );
    painter.rect_filled(label, 0.0, STEPPER_WELL);
    let stroke = egui::Stroke::new(1.0, STEPPER_BORDER);
    painter.vline(label.left(), label.y_range(), stroke);
    painter.vline(label.right(), label.y_range(), stroke);
    painter.rect_stroke(rect, 6.0, stroke, egui::StrokeKind::Inside);
    painter.text(
        label.center(),
        Align2::CENTER_CENTER,
        format!("Tour {turn}"),
        text::label_strong_font(ui.ctx(), STEPPER_TEXT),
        tokens::OVERLAY_ACCENT,
    );
    for (side, step, glyph, tooltip) in [
        (0.0, -1, "‹", "Tour précédent"),
        (STEPPER_BUTTON + label_width, 1, "›", "Tour suivant"),
    ] {
        let button = Rect::from_min_size(
            rect.min + egui::vec2(side, 0.0),
            egui::vec2(STEPPER_BUTTON, STEPPER_HEIGHT),
        );
        let target = *turn + step;
        let enabled = (1..=last).contains(&target);
        let response = ui.interact(button, id.with(step), Sense::click());
        let response = if enabled {
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tooltip)
        } else {
            response
        };
        let color = if !enabled {
            tokens::TEXT_DISABLED
        } else if response.hovered() {
            tokens::OVERLAY_ACCENT
        } else {
            tokens::OVERLAY_TEXT_MUTED
        };
        painter.text(
            button.center() - egui::vec2(0.0, 1.0),
            Align2::CENTER_CENTER,
            glyph,
            text::label_strong_font(ui.ctx(), 16.0),
            color,
        );
        if response.clicked() && enabled {
            *turn = target;
            tracing::info!(">>> clic historique.combats.tour {target}");
        }
    }
}

/// En-tête repliable d'une section du détail (`collapsible-header` du site) : médaillon, titre en
/// or, chevron à droite. Rend la ligne, le bord droit du titre et le clic.
fn collapsible_header(
    ui: &mut Ui,
    width: f32,
    height: f32,
    icon: design::DsIcon,
    title: &str,
    open: bool,
) -> (Rect, f32, bool) {
    let (row, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter_at(row);
    // Repliée, la section se voit repliée (2026-11-30, retour utilisateur : « très dur
    // visuellement de se rendre compte qu'il est collapse ») : une bande dorée — dégradé, filet
    // épais à gauche, contour —, un titre éclairci, « Afficher » et le chevron sur pastille.
    // Ouverte, la ligne reste sobre et son chevron s'efface un peu : le contraste vient de la
    // ligne repliée.
    if !open {
        // Pleine hauteur, sans marge : deux sections repliées se touchent, séparées par le
        // seul filet du bas (2026-11-30, « aucun écart lorsqu'ils sont fermés »).
        let strength = if response.hovered() { 1.3 } else { 1.0 };
        paint_horizontal_gradient(
            &painter,
            row,
            FOLD_GOLD.gamma_multiply(0.30 * strength),
            FOLD_GOLD.gamma_multiply(0.06 * strength),
        );
        painter.hline(
            row.x_range(),
            row.bottom() - 0.5,
            egui::Stroke::new(1.0, FOLD_GOLD.gamma_multiply(0.35)),
        );
        painter.rect_filled(
            Rect::from_min_size(row.min, egui::vec2(4.0, row.height())),
            0.0,
            FOLD_GOLD,
        );
    } else if response.hovered() {
        painter.rect_filled(row, 4.0, Color32::from_white_alpha(8));
    }
    super::paint_icon(
        ui,
        &painter,
        egui::pos2(row.left() + 12.0 + SECTION_ICON / 2.0, row.center().y),
        icon,
        SECTION_ICON,
        Color32::WHITE,
    );
    let title_rect = painter.text(
        egui::pos2(row.left() + 18.0 + SECTION_ICON, row.center().y),
        Align2::LEFT_CENTER,
        title,
        text::label_strong_font(ui.ctx(), 13.0),
        if open { tokens::TEXT_GOLD } else { FOLD_TITLE },
    );
    let caret = egui::pos2(row.right() - 18.0, row.center().y);
    if open {
        super::paint_caret(ui, &painter, caret, true, FOLD_CARET_OPEN);
    } else {
        painter.circle_filled(caret, 10.0, FOLD_GOLD);
        super::paint_caret(ui, &painter, caret, false, FOLD_INK);
        painter.text(
            egui::pos2(caret.x - 18.0, row.center().y),
            Align2::RIGHT_CENTER,
            "Afficher",
            text::label_strong_font(ui.ctx(), 12.5),
            tokens::TEXT_GOLD,
        );
    }
    if response.clicked() {
        tracing::info!(
            ">>> clic historique.combats.section {title} ({})",
            if open { "repliée" } else { "dépliée" }
        );
    }
    (row, title_rect.right(), response.clicked())
}

/// L'or d'une section repliée (bande, filet, pastille du chevron).
const FOLD_GOLD: Color32 = Color32::from_rgb(0xE9, 0xC4, 0x6F);
/// Le titre d'une section repliée, éclairci sur la bande.
const FOLD_TITLE: Color32 = Color32::from_rgb(0xFF, 0xE7, 0xB0);
/// Le chevron sombre posé sur la pastille dorée.
const FOLD_INK: Color32 = Color32::from_rgb(0x17, 0x14, 0x0C);
/// Le chevron d'une section ouverte, plus discret que l'or du titre.
const FOLD_CARET_OPEN: Color32 = Color32::from_rgb(0x9C, 0x8A, 0x64);

/// Remplit `rect` d'un dégradé horizontal de `left` à `right` (couleurs prémultipliées).
fn paint_horizontal_gradient(painter: &egui::Painter, rect: Rect, left: Color32, right: Color32) {
    let mut mesh = egui::Mesh::default();
    for (pos, color) in [
        (rect.left_top(), left),
        (rect.right_top(), right),
        (rect.right_bottom(), right),
        (rect.left_bottom(), left),
    ] {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

/// Les colonnes Alliés / Ennemis d'un combat, dans la grandeur et la vue choisies.
fn combat_columns(
    ui: &mut Ui,
    width: f32,
    inner_width: f32,
    fight: &FightRow,
    detail: &mut DetailState,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) {
    let column_gap = 16.0;
    let column_width = (inner_width - column_gap) / 2.0;
    let metric = detail.metric.get(&fight.id).copied().unwrap_or_default();
    // En vue « Tour » : chaque combattant recalculé sur ce tour, d'après les sorts de tout le
    // combat (lus une fois par grandeur).
    let turn_rows: Option<TurnRows> =
        (detail.view.get(&fight.id) == Some(&ViewMode::Turn)).then(|| {
            let turn = detail.turn.get(&fight.id).copied().unwrap_or(1);
            let all = detail
                .fight_spells
                .entry((fight.id, metric))
                .or_insert_with(|| {
                    ctx.store
                        .map(|store| {
                            store
                                .fight_spells(fight.id, metric.column())
                                .unwrap_or_else(|err| {
                                    tracing::warn!(%err, "historique : sorts illisibles");
                                    Vec::new()
                                })
                        })
                        .unwrap_or_default()
                });
            all.iter()
                .map(|(name, instance, spells)| {
                    let lines = spells_for_turn(spells, turn);
                    let total = lines.iter().map(|spell| spell.total).sum();
                    ((name.clone(), *instance), (total, lines))
                })
                .collect()
        });
    let has_turns = detail
        .fight_spells
        .get(&(fight.id, metric))
        .is_some_and(|all| {
            all.iter()
                .any(|(_, _, spells)| spells.iter().any(|spell| !spell.by_turn.is_empty()))
        });
    if turn_rows.is_some() && !has_turns {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.add(
                design::label("Le détail par tour n'a pas été enregistré pour ce combat.")
                    .align(egui::Align::Min)
                    .color(tokens::TEXT_DISABLED),
            );
        });
        ui.add_space(6.0);
    }
    let allies: Vec<&ParticipantRow> = fight.participants.iter().filter(|p| p.is_ally).collect();
    let enemies: Vec<&ParticipantRow> = fight.participants.iter().filter(|p| !p.is_ally).collect();
    // Les sorts des combattants dépliés, lus une fois par grandeur.
    for participant in &fight.participants {
        let key = participant_key(fight.id, participant);
        if detail.open_participants.contains(&key) {
            detail.spells.entry((key, metric)).or_insert_with(|| {
                ctx.store
                    .map(|store| {
                        store
                            .participant_spells(
                                fight.id,
                                &participant.name,
                                participant.instance_index,
                                metric.column(),
                            )
                            .unwrap_or_else(|err| {
                                tracing::warn!(%err, "historique : sorts illisibles");
                                Vec::new()
                            })
                    })
                    .unwrap_or_default()
            });
        }
    }
    let spell_rows = |participant: &ParticipantRow| -> usize {
        let key = (participant_key(fight.id, participant), metric);
        if !detail.open_participants.contains(&key.0) {
            return 0;
        }
        let count = match &turn_rows {
            Some(rows) => rows
                .get(&(participant.name.clone(), participant.instance_index))
                .map_or(0, |(_, spells)| spells.len()),
            None => detail.spells.get(&key).map_or(0, Vec::len),
        };
        count.max(1)
    };
    let column_height = |side: &[&ParticipantRow]| -> f32 {
        side.iter()
            .map(|p| PARTICIPANT_ROW + spell_rows(p) as f32 * SPELL_ROW)
            .sum::<f32>()
            .max(PARTICIPANT_ROW)
    };
    let (columns, _) = ui.allocate_exact_size(
        egui::vec2(
            width,
            22.0 + column_height(&allies).max(column_height(&enemies)),
        ),
        Sense::hover(),
    );
    let mut toggled = None;
    for (index, (title, side, bar, icon)) in [
        ("Alliés", &allies, ALLY_BAR, design::DsIcon::Allies),
        ("Ennemis", &enemies, ENEMY_BAR, design::DsIcon::Enemies),
    ]
    .into_iter()
    .enumerate()
    {
        let column = Rect::from_min_size(
            egui::pos2(
                columns.left() + 12.0 + index as f32 * (column_width + column_gap),
                columns.top(),
            ),
            egui::vec2(column_width, columns.height()),
        );
        let clicked = participants_column(
            ui,
            column,
            Column {
                title,
                icon,
                side,
                metric,
                bar,
                fight_id: fight.id,
                everyone: &fight.participants,
                detail,
                turn_rows: turn_rows.as_ref(),
            },
            ctx,
            textures,
        );
        toggled = toggled.or(clicked);
    }
    if let Some(key) = toggled {
        if !detail.open_participants.remove(&key) {
            detail.open_participants.insert(key);
        }
    }
}

/// La section Butin d'une victoire (`loot-section` du site) : repliable, kamas et nombre d'objets
/// dans l'en-tête, recherche et tri dès deux objets, « Aucun butin ramassé. » sans rien.
fn loot_section(
    ui: &mut Ui,
    width: f32,
    inner_width: f32,
    fight: &FightRow,
    detail: &mut DetailState,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) {
    let open = !detail.collapsed_loot.contains(&fight.id);
    let (row, title_right, clicked) = collapsible_header(
        ui,
        width,
        INFO_HEADER_HEIGHT,
        design::DsIcon::HeaderLoot,
        "Butin",
        open,
    );
    if clicked {
        detail.toggle_section(Section::Loot, fight.id);
    }
    let painter = ui.painter_at(row);
    let mut x = title_right + 10.0;
    if let Some(kamas) = fight.kamas_gained.filter(|&kamas| kamas > 0) {
        x = super::paint_amount_left(
            ui,
            &painter,
            egui::pos2(x, row.center().y),
            &format::thousands(kamas),
            text::label_strong_font(ui.ctx(), 13.0),
            tokens::TEXT_GOLD,
        ) + 10.0;
    }
    if !fight.loot.is_empty() {
        painter.text(
            egui::pos2(x, row.center().y),
            Align2::LEFT_CENTER,
            format!("{} objet(s)", fight.loot.len()),
            text::label_font(ui.ctx(), 13.0),
            tokens::OVERLAY_TEXT_MUTED,
        );
    }
    if !open {
        return;
    }
    if fight.loot.is_empty() {
        empty_line(ui, "Aucun butin ramassé.");
        ui.add_space(SECTION_GAP);
        return;
    }
    if fight.loot.len() > 1 {
        loot_controls(
            ui,
            12.0,
            inner_width,
            &mut detail.loot,
            "historique.combats.butin",
            ctx,
            textures,
        );
        ui.add_space(6.0);
    }
    let lines = detail.loot.apply(&fight.loot, ctx.catalog);
    if lines.is_empty() {
        empty_line(ui, "Aucun objet ne correspond à cette recherche.");
    }
    for (index, line) in lines.into_iter().enumerate() {
        let (row, _) =
            ui.allocate_exact_size(egui::vec2(width, LOOT_ROW.height + 2.0), Sense::hover());
        let row = Rect::from_min_size(
            row.min + egui::vec2(12.0, 1.0),
            egui::vec2(inner_width, LOOT_ROW.height),
        );
        // Un objet aux homonymes se corrige : clé plate, ou clic droit sur la ligne
        // (`LootListComponent.canInteract` du site).
        let name = items::item_name(line, ctx.catalog);
        let fixable = super::corrections::correctable(ctx, &name);
        let fix = items::paint_compact_item_with_fix(
            ui,
            ui.painter(),
            row,
            line,
            LOOT_ROW,
            fixable,
            ctx,
            textures,
        );
        if let Some(pos) = fix.and_then(|fix| {
            super::corrections::row_trigger(
                ui,
                row,
                fix,
                ui.id().with(("butin-correction", fight.id, index)),
            )
        }) {
            super::corrections::open(
                ui.ctx(),
                super::corrections::Request {
                    name,
                    current_id: line.item_id,
                    pos,
                    target: super::corrections::Target::FightLoot {
                        fight_id: fight.id,
                        item_name: line.item_name.clone(),
                        quantity: line.quantity,
                    },
                },
            );
        }
    }
    ui.add_space(SECTION_GAP);
}

/// Un message grisé, aligné sous un titre de section.
fn empty_line(ui: &mut Ui, message: &str) {
    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), Sense::hover());
    ui.painter_at(row).text(
        egui::pos2(row.left() + 18.0 + SECTION_ICON, row.center().y),
        Align2::LEFT_CENTER,
        message,
        text::label_font(ui.ctx(), 13.0),
        tokens::TEXT_DISABLED,
    );
}

/// La section Expérience (`collapsible-section` du site) : repliable, une ligne par allié qui a
/// gagné de l'expérience — portrait de sa classe, nom, gain.
fn xp_section(
    ui: &mut Ui,
    width: f32,
    fight: &FightRow,
    detail: &mut DetailState,
    ctx: &HistoryContext<'_>,
) {
    let xp: Vec<&ParticipantRow> = fight
        .participants
        .iter()
        .filter(|p| p.is_ally && p.xp_gained > 0)
        .collect();
    if xp.is_empty() {
        return;
    }
    let open = !detail.collapsed_xp.contains(&fight.id);
    let (_, _, clicked) = collapsible_header(
        ui,
        width,
        INFO_HEADER_HEIGHT,
        design::DsIcon::HeaderXp,
        "Expérience",
        open,
    );
    if clicked {
        detail.toggle_section(Section::Xp, fight.id);
    }
    if !open {
        return;
    }
    for participant in xp {
        // Clic droit : choisir la classe du personnage (`onXpContextMenu` du site).
        let (row, response) =
            ui.allocate_exact_size(egui::vec2(width, PARTICIPANT_ROW), Sense::click());
        if response.secondary_clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                reattribution::open(
                    ui.ctx(),
                    reattribution::Request::Class {
                        name: participant.name.clone(),
                        pos,
                    },
                );
            }
        }
        let painter = ui.painter_at(row);
        let icon = Rect::from_min_size(
            egui::pos2(row.left() + 12.0, row.center().y - PARTICIPANT_ICON / 2.0),
            egui::vec2(PARTICIPANT_ICON, PARTICIPANT_ICON),
        );
        if let Some(class) = super::ally_class(
            ctx,
            &participant.name,
            participant.class_name.as_deref(),
            participant.gender,
        ) {
            super::paint_portrait(ui, &painter, icon, class, false, ctx);
        }
        painter.text(
            egui::pos2(icon.right() + 8.0, row.center().y),
            Align2::LEFT_CENTER,
            &participant.name,
            text::label_font(ui.ctx(), 13.0),
            Color32::WHITE,
        );
        painter.text(
            egui::pos2(row.right() - 18.0, row.center().y),
            Align2::RIGHT_CENTER,
            format!("+{}", format::thousands(participant.xp_gained)),
            text::label_strong_font(ui.ctx(), 13.0),
            WON,
        );
    }
    ui.add_space(SECTION_GAP);
}

/// Recherche et tri du butin (`loot-controls-row` du site) : le champ prend toute la largeur
/// laissée par le switch `Az` / `Nb` / gemme de rareté ; un reclic sur le tri actif inverse son
/// sens, que l'infobulle de la case dit par ▼ / ▲.
pub(super) fn loot_controls(
    ui: &mut Ui,
    indent: f32,
    inner_width: f32,
    filter: &mut LootFilter,
    log_name: &str,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) {
    let gem = textures
        .resolve(
            ui.ctx(),
            ctx.remote_icons,
            &IconRef::for_rarity(WakfuRarity::Old),
        )
        .map(|texture| texture.id());
    let tooltip = |mode: LootSort, label: &str| {
        if filter.sort == mode {
            format!("{label} {}", if filter.reverse { "▲" } else { "▼" })
        } else {
            label.to_string()
        }
    };
    let (name_tip, quantity_tip, rarity_tip) = (
        tooltip(LootSort::Name, "Nom"),
        tooltip(LootSort::Quantity, "Quantité"),
        tooltip(LootSort::Rarity, "Rareté"),
    );
    let before = filter.sort;
    let switch = super::switch(&mut filter.sort)
        .text_size(LOOT_SWITCH_TEXT)
        .width(LOOT_SWITCH_WIDTH)
        .slot(LootSort::Name, name_tip)
        .glyph("Az")
        .slot(LootSort::Quantity, quantity_tip)
        .glyph("Nb")
        .slot(LootSort::Rarity, rarity_tip)
        .image(gem)
        .reclickable(true)
        .log_name(format!("{log_name}.tri"));
    let switch_width = switch.desired_size().x;
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_space(indent);
        let gap = ui.spacing().item_spacing.x;
        ui.add(
            super::search_field(&mut filter.query, "Rechercher un objet...")
                .clearable(true)
                .width(inner_width - switch_width - gap)
                .log_name(format!("{log_name}.recherche")),
        );
        changed = ui.add(switch).changed();
    });
    if changed {
        filter.reverse = filter.sort == before && !filter.reverse;
    }
}

/// Une colonne de combattants : titre, puis une ligne par combattant (icône, nom, valeur, part du
/// camp et barre proportionnelle), triés par valeur décroissante.
#[allow(clippy::too_many_arguments)]
/// Ce qu'une colonne Alliés / Ennemis peint.
struct Column<'a> {
    title: &'a str,
    /// Médaillon du camp (`header-allies` / `header-enemies` du site).
    icon: design::DsIcon,
    side: &'a [&'a ParticipantRow],
    metric: Metric,
    bar: Color32,
    fight_id: i64,
    /// Tous les combattants du combat : à qui réattribuer un sort.
    everyone: &'a [ParticipantRow],
    detail: &'a DetailState,
    /// En vue « Tour » : valeurs et sorts recalculés sur le tour affiché.
    turn_rows: Option<&'a TurnRows>,
}

/// Une colonne de combattants, chacun dépliable sur ses sorts. Rend le combattant cliqué.
fn participants_column(
    ui: &Ui,
    column: Rect,
    Column {
        title,
        icon,
        side,
        metric,
        bar,
        fight_id,
        everyone,
        detail,
        turn_rows,
    }: Column<'_>,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) -> Option<ParticipantKey> {
    let mut clicked = None;
    let painter = ui.painter_at(column.expand(2.0));
    let turn_row = |p: &ParticipantRow| {
        turn_rows.map(|rows| {
            rows.get(&(p.name.clone(), p.instance_index))
                .map_or((0, &[][..]), |(value, spells)| (*value, spells.as_slice()))
        })
    };
    let value_of = |p: &ParticipantRow| turn_row(p).map_or_else(|| metric.of(p), |(v, _)| v);
    let mut rows: Vec<&ParticipantRow> = side.to_vec();
    rows.sort_by_key(|p| std::cmp::Reverse(value_of(p)));
    let total: i64 = rows.iter().map(|p| value_of(p)).sum();
    let best = rows
        .iter()
        .map(|p| value_of(p).abs())
        .max()
        .unwrap_or(0)
        .max(1);
    // En-tête : médaillon du camp, titre, total du camp (`half-header` du site).
    let header_y = column.top() + 9.0;
    super::paint_icon(
        ui,
        &painter,
        egui::pos2(column.left() + 9.0, header_y),
        icon,
        16.0,
        Color32::WHITE,
    );
    painter.text(
        egui::pos2(column.left() + 22.0, header_y),
        Align2::LEFT_CENTER,
        title,
        text::label_strong_font(ui.ctx(), 12.0),
        tokens::OVERLAY_TEXT_MUTED,
    );
    painter.text(
        egui::pos2(column.right() - 6.0, header_y),
        Align2::RIGHT_CENTER,
        format::thousands(total),
        text::label_strong_font(ui.ctx(), 12.0),
        Color32::WHITE,
    );
    if rows.is_empty() {
        painter.text(
            egui::pos2(
                column.left() + 6.0,
                column.top() + 22.0 + PARTICIPANT_ROW / 2.0 - 2.0,
            ),
            Align2::LEFT_CENTER,
            empty_message(metric, icon == design::DsIcon::Allies),
            text::label_font(ui.ctx(), 12.0),
            tokens::TEXT_DISABLED,
        );
        return None;
    }
    // Plusieurs combattants du même nom : « #i » les distingue (`displayName` du site), `i`
    // compté à partir de 1 dans l'ordre des instances — la base mêle les rangs de l'overlay (à
    // partir de 0) et ceux importés du site (à partir de 1).
    let homonym_rank = |p: &ParticipantRow| -> Option<usize> {
        let same = side.iter().filter(|other| other.name == p.name);
        (same.clone().count() > 1).then(|| {
            1 + same
                .filter(|other| other.instance_index < p.instance_index)
                .count()
        })
    };
    let mut top = column.top() + 22.0;
    for participant in rows {
        let row = Rect::from_min_size(
            egui::pos2(column.left(), top),
            egui::vec2(column.width(), PARTICIPANT_ROW - 4.0),
        );
        let value = value_of(participant);
        let key = participant_key(fight_id, participant);
        // Dépliable s'il a des sorts à montrer (`hasDetail`) : en vue « Tour » on le sait ; en
        // cumulé, un total nul n'a pas de sort derrière lui.
        let has_detail = match turn_row(participant) {
            Some((_, spells)) => !spells.is_empty(),
            None => value != 0,
        };
        let open = has_detail && detail.open_participants.contains(&key);
        // Un allié se clique aussi sans détail : son clic droit choisit sa classe.
        let mut response = ui.interact(
            row,
            ui.id().with(("historique.combattant", &key)),
            if has_detail || participant.is_ally {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if has_detail {
            response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        if participant.is_ally && response.secondary_clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                reattribution::open(
                    ui.ctx(),
                    reattribution::Request::Class {
                        name: participant.name.clone(),
                        pos,
                    },
                );
            }
        }
        if has_detail && response.clicked() {
            tracing::info!(
                ">>> clic historique.combats.combattant {} ({})",
                participant.name,
                if open { "replié" } else { "déplié" }
            );
            clicked = Some(key.clone());
        }
        // Barre en fond de ligne, proportionnelle au meilleur du camp.
        painter.rect_filled(row, 3.0, BAR_TRACK);
        if response.hovered() {
            painter.rect_filled(row, 3.0, Color32::from_white_alpha(10));
        }
        let fill = Rect::from_min_size(
            row.min,
            egui::vec2(row.width() * value.abs() as f32 / best as f32, row.height()),
        );
        painter.rect_filled(fill, 3.0, bar.gamma_multiply(0.45));
        // KO ou fuite : un pictogramme avant l'icône, avec son infobulle (`ko-icon`, `fled-icon`).
        let status = if participant.defeated {
            Some((Status::Ko, "KO"))
        } else if participant.fled {
            Some((Status::Fled, "A fui"))
        } else {
            None
        };
        let mut left = row.left() + 4.0;
        if let Some((kind, tip)) = status {
            let glyph = Rect::from_min_size(
                egui::pos2(left, row.center().y - 8.0),
                egui::vec2(16.0, 16.0),
            );
            paint_status(&painter, glyph, kind);
            ui.interact(
                glyph,
                ui.id().with(("historique.statut", &key)),
                Sense::hover(),
            )
            .on_hover_text(tip);
            left = glyph.right() + 2.0;
        }
        let icon_rect = Rect::from_center_size(
            egui::pos2(left + PARTICIPANT_ICON / 2.0, row.center().y),
            egui::vec2(PARTICIPANT_ICON, PARTICIPANT_ICON),
        );
        // Un allié : le portrait de sa classe (grisé s'il est KO), d'après « Personnages » s'il y
        // figure ; un ennemi, ou un allié sans classe connue : l'icône du monstre.
        let class = if participant.is_ally {
            super::ally_class(
                ctx,
                &participant.name,
                participant.class_name.as_deref(),
                participant.gender,
            )
        } else {
            participant
                .class_name
                .as_deref()
                .map(|class| (class, participant.gender))
        };
        let painted = class.is_some_and(|class| {
            super::paint_portrait(ui, &painter, icon_rect, class, participant.defeated, ctx)
        });
        if !painted {
            if let Some(icon) = ctx
                .catalog
                .find_monster_icon(&participant.name, participant.monster_id)
            {
                super::paint_remote_icon(
                    ui,
                    &painter,
                    icon_rect,
                    &icon,
                    ctx.remote_icons,
                    textures,
                );
            }
        }
        let value_rect = painter.text(
            egui::pos2(row.right() - 6.0, row.center().y),
            Align2::RIGHT_CENTER,
            format::thousands(value),
            text::label_strong_font(ui.ctx(), 13.0),
            Color32::WHITE,
        );
        let mut name_left = icon_rect.right() + 8.0;
        if has_detail {
            super::paint_caret(
                ui,
                &painter,
                egui::pos2(icon_rect.right() + 12.0, row.center().y),
                open,
                tokens::OVERLAY_TEXT_MUTED,
            );
            name_left += 14.0;
        }
        let name_rect = Rect::from_min_max(
            egui::pos2(name_left, row.top()),
            egui::pos2(value_rect.left() - 8.0, row.bottom()),
        );
        let name = match homonym_rank(participant) {
            Some(rank) => format!("{} #{rank}", participant.name),
            None => participant.name.clone(),
        };
        painter.with_clip_rect(name_rect).text(
            name_rect.left_center(),
            Align2::LEFT_CENTER,
            name,
            text::label_font(ui.ctx(), 13.0),
            // KO ou en fuite sans rien fait : la ligne s'efface (`ko-zero`, `fled-zero`).
            if value == 0 && (participant.defeated || participant.fled) {
                tokens::OVERLAY_TEXT_MUTED
            } else {
                Color32::WHITE
            },
        );
        top += PARTICIPANT_ROW;
        if open {
            let spells = match turn_row(participant) {
                Some((_, spells)) => spells,
                None => detail
                    .spells
                    .get(&(key, metric))
                    .map_or(&[][..], Vec::as_slice),
            };
            top = paint_spells(
                ui,
                &painter,
                column,
                top,
                participant,
                spells,
                metric != Metric::Armor,
                // Seuls les dégâts se réattribuent (`statKind() === 'damage'` du site).
                (metric == Metric::Damage).then_some((fight_id, everyone)),
                ctx,
                textures,
            );
        }
    }
    clicked
}

/// Les sorts d'un combattant déplié, sous sa ligne : nom, part par élément (en couleur), total.
/// Rend le haut de la ligne suivante.
#[allow(clippy::too_many_arguments)]
fn paint_spells(
    ui: &Ui,
    painter: &egui::Painter,
    column: Rect,
    mut top: f32,
    caster: &ParticipantRow,
    spells: &[SpellLine],
    show_elements: bool,
    reassign: Option<(i64, &[ParticipantRow])>,
    ctx: &HistoryContext<'_>,
    textures: &mut RemoteIconTextures,
) -> f32 {
    let left = column.left() + 34.0;
    let right = column.right() - 6.0;
    if spells.is_empty() {
        painter.text(
            egui::pos2(left, top + SPELL_ROW / 2.0 - 2.0),
            Align2::LEFT_CENTER,
            "Aucun sort enregistré.",
            text::label_font(ui.ctx(), 12.0),
            tokens::TEXT_DISABLED,
        );
        return top + SPELL_ROW;
    }
    for spell in spells {
        let center_y = top + SPELL_ROW / 2.0 - 2.0;
        let total_rect = painter.text(
            egui::pos2(right, center_y),
            Align2::RIGHT_CENTER,
            format::thousands(spell.total),
            text::label_strong_font(ui.ctx(), 12.0),
            Color32::WHITE,
        );
        let mut x = total_rect.left() - 10.0;
        let mut elements = spell.by_element.clone();
        elements.sort_by_key(|(_, value)| std::cmp::Reverse(*value));
        // L'armure n'a pas d'élément (`showElements` du site) : rien entre le nom et le total.
        if show_elements {
            for (element, value) in elements.iter().rev() {
                let rect = painter.text(
                    egui::pos2(x, center_y),
                    Align2::RIGHT_CENTER,
                    format::thousands(*value),
                    text::label_font(ui.ctx(), 11.0),
                    element_color(element),
                );
                x = rect.left() - 8.0;
            }
        }
        // L'icône du sort, résolue comme sur le panneau Combat : référentiel des classes pour un
        // allié (par sa classe), des monstres pour un ennemi (par son id).
        let resolved = overlay_engine::resolve_spell(
            caster.is_ally,
            caster.class_name.as_deref(),
            caster.monster_id,
            &spell.spell,
        );
        let icon_rect = Rect::from_center_size(
            egui::pos2(left + SPELL_ICON / 2.0, center_y),
            egui::vec2(SPELL_ICON, SPELL_ICON),
        );
        painter.rect_filled(
            icon_rect,
            3.0,
            Color32::from_rgba_premultiplied(0, 0, 0, 90),
        );
        if let Some(icon) = resolved.and_then(|spell| spell.icon) {
            super::paint_remote_icon(ui, painter, icon_rect, icon, ctx.remote_icons, textures);
        }
        let name_left = icon_rect.right() + 6.0;
        let name_rect = Rect::from_min_max(
            egui::pos2(name_left, top),
            egui::pos2(x, top + SPELL_ROW - 2.0),
        );
        let label = resolved.map_or(spell.spell.as_str(), |spell| spell.name);
        // Clic droit : réattribuer ce sort à un autre combattant (`onSpellContextMenu`).
        let mut tint = tokens::OVERLAY_TEXT_MUTED;
        if let Some((fight_id, everyone)) = reassign {
            let line = Rect::from_min_max(
                egui::pos2(column.left() + 4.0, top),
                egui::pos2(column.right(), top + SPELL_ROW - 2.0),
            );
            let response = ui
                .interact(
                    line,
                    ui.id().with((
                        "historique.sort",
                        fight_id,
                        &caster.name,
                        caster.instance_index,
                        &spell.spell,
                    )),
                    Sense::click(),
                )
                .on_hover_text("Clic droit pour réattribuer");
            if response.hovered() {
                tint = Color32::WHITE;
            }
            if response.secondary_clicked() {
                if let Some(pos) = response.interact_pointer_pos() {
                    reattribution::open(
                        ui.ctx(),
                        reattribution::Request::Spell {
                            fight_id,
                            spell: spell.spell.clone(),
                            spell_label: label.to_string(),
                            from: (caster.name.clone(), caster.instance_index),
                            candidates: reassign_candidates(everyone, caster),
                            pos,
                        },
                    );
                }
            }
        }
        painter.with_clip_rect(name_rect).text(
            egui::pos2(name_left, center_y),
            Align2::LEFT_CENTER,
            label,
            text::label_font(ui.ctx(), 12.0),
            tint,
        );
        top += SPELL_ROW;
    }
    top
}

/// Les autres combattants de `everyone`, vers qui réattribuer un sort de `from` : rang `#i` dès
/// que plusieurs partagent un nom (`displayName` du site).
fn reassign_candidates(
    everyone: &[ParticipantRow],
    from: &ParticipantRow,
) -> Vec<reattribution::Candidate> {
    everyone
        .iter()
        .filter(|p| !(p.name == from.name && p.instance_index == from.instance_index))
        .map(|p| {
            let same = everyone.iter().filter(|other| other.name == p.name);
            let label = if same.clone().count() > 1 {
                let rank = 1 + same
                    .filter(|other| other.instance_index < p.instance_index)
                    .count();
                format!("{} #{rank}", p.name)
            } else {
                p.name.clone()
            };
            reattribution::Candidate {
                name: p.name.clone(),
                instance_index: p.instance_index,
                label,
                is_ally: p.is_ally,
                monster_id: p.monster_id,
                class_name: p.class_name.clone(),
                gender: p.gender,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn participant(name: &str, ally: bool, damage: i64) -> ParticipantRow {
        ParticipantRow {
            instance_index: 0,
            name: name.to_string(),
            is_ally: ally,
            monster_id: None,
            class_name: None,
            gender: overlay_engine::Gender::M,
            damage,
            heal: 0,
            armor: 0,
            defeated: false,
            fled: false,
            xp_gained: 0,
        }
    }

    fn fight(id: i64, at: i64, run: Option<&str>, enemies: &[(&str, i64)]) -> FightRow {
        let mut participants = vec![participant("Moi", true, 100)];
        participants.extend(
            enemies
                .iter()
                .map(|(name, damage)| participant(name, false, *damage)),
        );
        FightRow {
            id,
            started_at: at,
            duration_ms: Some(65_400),
            won: true,
            abandoned: false,
            turns: 3,
            xp_gained: 0,
            kamas_gained: None,
            dungeon_id: run.map(|_| 7),
            dungeon_run_key: run.map(str::to_string),
            fight_type: None,
            participants,
            loot: Vec::new(),
        }
    }

    #[test]
    fn les_combats_d_un_run_sont_reunis() {
        let fights = [
            fight(3, 3_000, Some("run"), &[("Boss", 1)]),
            fight(2, 2_000, None, &[("Bouftou", 1)]),
            fight(1, 1_000, Some("run"), &[("Salle", 1)]),
        ];
        let refs: Vec<&FightRow> = fights.iter().collect();
        let entries = entries(&refs);
        assert_eq!(entries.len(), 2);
        match &entries[0] {
            Entry::Run { fights, dungeon_id } => {
                assert_eq!(fights.iter().map(|f| f.id).collect::<Vec<_>>(), vec![3, 1]);
                assert_eq!(*dungeon_id, Some(7));
            }
            other => panic!("run attendu, trouvé {other:?}"),
        }
        assert!(matches!(entries[1], Entry::Single(f) if f.id == 2));
        // Une clé de run seule ne fait pas de run.
        let lone = [fight(4, 4_000, Some("seul"), &[])];
        let refs: Vec<&FightRow> = lone.iter().collect();
        assert!(matches!(super::entries(&refs)[0], Entry::Single(_)));
    }

    #[test]
    fn la_vue_tour_ne_garde_que_les_sorts_du_tour() {
        use overlay_history::read::SpellTurn;
        let turn = |turn, total| SpellTurn {
            turn,
            total,
            by_element: vec![("Feu".to_string(), total)],
        };
        let spell = |name: &str, total, by_turn| SpellLine {
            spell: name.to_string(),
            total,
            by_element: vec![("Feu".to_string(), total)],
            by_turn,
        };
        let spells = [
            spell("Épée divine", 120, vec![turn(1, 50), turn(2, 70)]),
            spell("Colère", 300, vec![turn(1, 300)]),
            spell("Bond", 0, vec![turn(2, 0)]),
            spell("Ancien", 40, Vec::new()),
        ];
        let first = super::spells_for_turn(&spells, 1);
        let names: Vec<(&str, i64)> = first.iter().map(|s| (s.spell.as_str(), s.total)).collect();
        assert_eq!(names, vec![("Colère", 300), ("Épée divine", 50)]);
        let second = super::spells_for_turn(&spells, 2);
        assert_eq!(second.len(), 1, "un tour à zéro ne compte pas");
        assert_eq!(second[0].total, 70);
        assert!(super::spells_for_turn(&spells, 3).is_empty());
    }

    #[test]
    fn le_butin_se_filtre_et_se_trie() {
        let catalog = CatalogIndex::default();
        let line = |name: &str, quantity| ItemLine {
            item_id: None,
            item_name: Some(name.to_string()),
            quantity,
        };
        let loot = [line("Plume", 2), line("Étoffe", 9), line("Bave", 5)];
        let names = |lines: Vec<&ItemLine>| -> Vec<String> {
            lines
                .iter()
                .map(|l| l.item_name.clone().unwrap_or_default())
                .collect()
        };
        assert_eq!(
            names(sorted_loot(&loot, "", LootSort::Quantity, &catalog)),
            vec!["Étoffe", "Bave", "Plume"]
        );
        assert_eq!(
            names(sorted_loot(&loot, "", LootSort::Name, &catalog)),
            vec!["Bave", "Étoffe", "Plume"],
            "accents ignorés"
        );
        assert_eq!(
            names(sorted_loot(
                &loot,
                &normalize_wakfu_name("étof"),
                LootSort::Name,
                &catalog
            )),
            vec!["Étoffe"]
        );
    }

    #[test]
    fn hors_donjon_les_combats_vont_sous_familles() {
        let catalog = CatalogIndex::default();
        let dungeons = DungeonIndex::default();
        let fights = [
            fight(3, 3_000, None, &[("Bouftou", 5), ("Bouftou", 5)]),
            fight(2, 2_000, None, &[("Tofu", 5)]),
            fight(1, 1_000, None, &[("Bouftou", 5), ("Bouftou", 9)]),
        ];
        let refs: Vec<&FightRow> = fights.iter().collect();
        let all = entries(&refs);
        let kept: Vec<&Entry> = all.iter().collect();
        let groups = type_groups(&kept, &catalog, &dungeons);
        let labels: Vec<&str> = groups.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, vec!["Bouftou", "Tofu"]);
        assert_eq!(groups[0].section.as_deref(), Some("Familles"));
        assert_eq!(groups[1].section, None);
        assert_eq!(groups[0].count, "2 combats");
    }

    #[test]
    fn illustration_et_recherche() {
        let catalog = CatalogIndex::default();
        let dungeons = DungeonIndex::default();
        let crowd = fight(1, 0, None, &[("Bouftou", 5), ("Bouftou", 5), ("Chef", 50)]);
        assert_eq!(
            illustration(&crowd, &catalog, &dungeons).map(|p| p.name.as_str()),
            Some("Bouftou"),
            "le plus nombreux"
        );
        let duel = fight(2, 0, None, &[("Tofu", 5), ("Chef", 50)]);
        assert_eq!(
            illustration(&duel, &catalog, &dungeons).map(|p| p.name.as_str()),
            Some("Chef"),
            "sinon le plus de dégâts"
        );
        assert!(matches(&crowd, &normalize_wakfu_name("bouf"), &catalog));
        assert!(matches(&crowd, "moi", &catalog));
        assert!(!matches(&crowd, "tofu", &catalog));
        assert_eq!(duration(65_400), "1 min 5sec.");
        assert_eq!(fight_count(1), "1 combat");
    }

    /// Personne n'a frappé : l'ennemi qui a une icône l'emporte sur celui qui n'en a pas (un
    /// Tristepin passait devant le Maine Cooyne, 2026-11-28).
    #[test]
    fn a_degats_egaux_l_ennemi_avec_icone() {
        let catalog = CatalogIndex::from_json(&serde_json::json!({
            "monsters": [[1816, "Maine Cooyne", "117601816", 20, 0, 0, 0]],
        }));
        let dungeons = DungeonIndex::default();
        let calm = fight(3, 0, None, &[("Maine Cooyne", 0), ("Tristepin", 0)]);
        assert_eq!(
            illustration(&calm, &catalog, &dungeons).map(|p| p.name.as_str()),
            Some("Maine Cooyne")
        );
    }
}
