//! Agrégation `LogEntry` → `SessionSnapshot`, en Rust, **pas** vendue depuis `StatsStoreService`.
//!
//! Volontairement minimal pour ce qu'affiche L2 (dégâts du combat en cours, récap de session) —
//! pas d'extraction de `StatsStoreService` (2 755 l., couplé Angular, décision encore ouverte,
//! voir docs/plan-architecture.md §14 point 3) pour ce périmètre. La synchro serveur (§7, L5),
//! elle, EXIGE une parité plus stricte sur certains points précis : le regroupement de combats de
//! donjon multi-salles (`resolve_dungeon_assignment`, voir `dungeon_run.rs`) et la corrélation
//! kamas↔achat HDV (`consider_hdv_kama_gain`) sont désormais portés ici, vérifiés directement
//! contre le dépôt web (`../wakfu-companion`, disponible en local) plutôt que redevinés.
//!
//! **`summonedBy` suivi depuis le 2026-09-02** (retour utilisateur, captures d'écran à l'appui :
//! une invocation alliée — mécanisme, totem — s'affichait à tort côté ennemis) : une
//! `FighterJoinedEntry` dont `summoned_by` est renseigné n'obtient JAMAIS de ligne dans
//! `snapshot.fighters` (ni alliée ni ennemie) — miroir du `return` anticipé de
//! `registerFighterJoin` (`stats-store.service.ts`) sur `summonNames`, voir `FightWorking::
//! summon_names`. Volontairement PAS un héritage complet du camp de l'invocateur (le web
//! lui-même n'affiche jamais l'invocation comme une ligne à part, avec sa propre classe/icône —
//! seul le filtrage compte ici) : ce serait aller au-delà de ce que `StatsStoreService` fait
//! réellement, contraire à la raison d'être du choix QuickJS (§2 du plan). `summoned_by`
//! lui-même reste résolu par le TS vendu (`log-parser.ts::parseFighterJoin`), protégé côté hôte
//! par `hostIsKnownMonsterName` (voir `quickjs_engine.rs`) contre un vrai monstre qui se révèle
//! (mimique, brèche) — jamais avalé à tort par le repli "invocation sans annonce" du parser.
//!
//! **Combats multiples simultanés** (2026-09-01, retour utilisateur multi-compte en test réel) :
//! `wakfu.log` est **partagé et entrelacé** par toutes les instances du client lancées sous le même
//! compte Windows (contrairement à Dofus, qui écrit un fichier par instance — vérifié sur le
//! disque) ; deux personnages en combat simultané produisent donc deux `fight_id` dont les lignes
//! s'entremêlent dans le même flux. `SessionState` suit chaque combat indépendamment
//! (`fights: HashMap<i64, FightWorking>`), et `overlay-ui` retrouve celui d'un personnage donné via
//! `SessionSnapshot::fight_for_character` (une fenêtre overlay par fenêtre de jeu, chacune montrant
//! le combat de SON personnage).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::catalog::CatalogIndex;
use crate::class_breed::class_for_breed;
use crate::dungeon::{DungeonEntry, DungeonIndex};
use crate::dungeon_run::{
    enemy_composition_key, find_dungeon_for_enemies, group_dungeon_runs, DungeonHistoryEntry,
    GroupableFight,
};
use crate::history::{
    fight_signature, pact_extraction_signature, purchase_signature, trade_signature,
    FightLootPayload, FightParticipantPayload, FightPayload, FightSide, FightSpellPayload,
    FightSpellTurnPayload, HistoryEventKind, HistoryPayload, PactExtractionItemPayload,
    PactExtractionPayload, PurchasePayload, SyncEvent, TradeDirection, TradeItemPayload,
    TradePayload, HDV_KAMAS_SALE_ITEM,
};
use crate::log_time::{format_iso_utc, time_of_day_ms, LogClock, LogDateTracker};
use crate::model::{DamageElement, FightResult, LogEntry};
use crate::roster::{normalize_wakfu_name, Gender, RosterIndex};
use crate::watchlist::{WatchlistEntry, WatchlistKind, WatchlistState};

/// Fenêtre de corrélation perte de kamas → ramassage suivant pour reconnaître un achat marchand/
/// HDV — miroir exact de `PURCHASE_WINDOW_MS` (`stats-store.service.ts`). Réutilisée aussi pour
/// corréler un gain de kamas hors combat à un échange tout juste conclu (voir
/// `SessionState::consider_hdv_kama_gain`/`resolve_pending_hdv_kama_gain`) — même fenêtre côté web
/// (`considerHdvKamaGain`).
const PURCHASE_WINDOW_MS: i64 = 2_000;

/// Délai de grâce, en ms, prolongé à chaque `LogEntry::InteractiveWalkon` (élément interactif du
/// décor — le pacte notamment) ET à chaque ramassage qui rejoint le lot d'extraction courant,
/// au-delà duquel la fenêtre d'extraction de pacte se ferme — miroir exact de
/// `PACT_EXTRACTION_WINDOW_MS` (`stats-store.service.ts`), calibré côté web sur un vrai fichier
/// utilisateur (écarts de 30 à 80 s entre un WALKON et le premier ramassage qu'il corrèle).
const PACT_EXTRACTION_WINDOW_MS: i64 = 3 * 60 * 1000;

/// Inactivité, en ms, au-delà de laquelle une session marchand/HDV encore « ouverte » (voir
/// `SessionState::in_market_occupation`) est considérée comme abandonnée — miroir exact de
/// `MARKET_IDLE_MS` (`stats-store.service.ts`). Le jeu n'écrit pas toujours la fermeture : sur
/// `tests/wakfu.log` (2026-08-04), l'ouverture de 20:33:04 n'en a jamais, et sans ce délai tout le
/// butin de la soirée passerait pour des retraits HDV.
const MARKET_IDLE_MS: i64 = 60_000;

/// Résout `itemId`/`itemName`, mutuellement exclusifs — miroir exact d'`HistorySyncService.
/// itemPayload` (`history-sync.service.ts`) : un id catalogue connu remplace TOUJOURS le nom brut
/// (jamais les deux à la fois), et un objet non résolu (catalogue pas encore chargé, ou nom que le
/// référentiel ne connaît pas) retombe sur le nom brut seul.
fn item_payload(catalog: Option<&CatalogIndex>, name: &str) -> (Option<i64>, Option<String>) {
    match catalog.and_then(|c| c.find_item_id(name)) {
        Some(id) => (Some(id), None),
        None => (None, Some(name.to_string())),
    }
}

/// Étiquette d'élément telle qu'attendue dans `FightSpellPayload::by_element` — miroir des clés de
/// `DAMAGE_ELEMENTS` (`log-parser.ts`) : mêmes chaînes françaises que celles déjà affichées dans le
/// log lui-même, `element` n'étant reconstruit ici que pour ce besoin d'agrégation (aucun autre
/// consommateur overlay n'a besoin de sérialiser `DamageElement`, voir sa doc dans `model.rs`).
fn damage_element_label(element: DamageElement) -> &'static str {
    match element {
        DamageElement::Neutre => "Neutre",
        DamageElement::Terre => "Terre",
        DamageElement::Feu => "Feu",
        DamageElement::Eau => "Eau",
        DamageElement::Air => "Air",
        DamageElement::Lumiere => "Lumière",
        DamageElement::Stasis => "Stasis",
        DamageElement::Inconnu => "Inconnu",
    }
}

/// Données de référence nécessaires à la construction des événements d'historique (L5, §7.1 du
/// plan) et à la classification d'un allié (§2 du plan) — regroupées pour éviter une signature à
/// rallonge sur `SessionState::apply`/`build_fight_sync_event`. Toutes optionnelles : un champ
/// `None` signifie simplement « pas encore chargé/résolu », jamais une erreur (voir chaque champ
/// consommé pour son repli précis).
#[derive(Clone, Copy, Default)]
struct ApplyContext<'a> {
    roster: Option<&'a RosterIndex>,
    catalog: Option<&'a CatalogIndex>,
    dungeons: Option<&'a DungeonIndex>,
    /// Code du serveur de jeu déduit du dernier personnage du roster reconnu dans le log — voir
    /// `Engine::current_game_server`. Calculé une fois par ligne par l'appelant (`Engine::
    /// ingest_batch`), jamais recalculé ici : `SessionState` ne connaît ni le roster complet ni
    /// l'historique des personnages déjà croisés (portés par `Engine`, voir sa doc).
    game_server: Option<&'a str>,
    /// Reflet de `Engine::in_initial_sweep` (voir sa doc) — `true` tant que la ligne courante fait
    /// partie d'un rattrapage (premier lancement, reconnexion, ou rotation de `wakfu.log`), jamais
    /// une ligne lue "en direct". Sert UNIQUEMENT à `FighterJoined` (voir `FightWorking::
    /// pending_restored_joins`) : un combat restauré depuis `fight_store` (§9 du plan) revoit, lors
    /// de ce rattrapage, les MÊMES lignes `[_FL_]` qui avaient déjà construit son
    /// `FightSnapshot::fighters` persisté avant l'arrêt de l'overlay (`wakfu.log` n'est pas rejoué
    /// depuis zéro seulement s'il a été rotaté pendant l'arrêt, voir la doc de `fight_store.rs`) —
    /// sans ce distinguo, chaque ligne rejouée ajoutait un DOUBLON de combattant déjà restauré (bug
    /// réel, retour utilisateur 2026-09-04, captures à l'appui : alliés/ennemis dupliqués dès qu'un
    /// combat en cours survit à un redémarrage).
    in_initial_sweep: bool,
}

/// `Serialize`/`Deserialize` servent à la persistance disque du combat en cours (voir
/// `fight_store.rs`, §9 du plan) — restauration après un redémarrage de l'overlay survenu pendant
/// une rotation de `wakfu.log`.
/// Une ventilation par tour : sort → numéro de tour (à partir de 1) → élément → montant.
pub type SpellTurns = HashMap<String, BTreeMap<i64, HashMap<String, i64>>>;

/// Les trois ventilations par tour d'un combattant (dégâts, soins, armure) — miroir de
/// `SpellAgg.byTurn` (`stats-store.service.ts`). Le site ne les gardait qu'en mémoire ; l'overlay
/// les enregistre avec le combat (`FightSpellPayload::by_turn`), d'où la vue « Tour » de la
/// fenêtre d'historique.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TurnSpells {
    #[serde(default)]
    pub damage: SpellTurns,
    #[serde(default)]
    pub heal: SpellTurns,
    #[serde(default)]
    pub armor: SpellTurns,
}

impl TurnSpells {
    fn add(map: &mut SpellTurns, spell: &str, turn: i64, element: &str, amount: i64) {
        *map.entry(spell.to_string())
            .or_default()
            .entry(turn)
            .or_default()
            .entry(element.to_string())
            .or_insert(0) += amount;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FighterDamage {
    pub name: String,
    pub is_ally: bool,
    pub total_damage: i64,
    pub total_heal: i64,
    /// Armure DONNÉE par ce combattant (jamais l'armure qu'il reçoit d'un tiers, ni une perte
    /// d'armure : le parser vendu n'émet `LogEntry::Armor` que pour un gain, voir `ARMOR_RE` dans
    /// `engine-js/src/log-parser.ts`) — pendant exact de `total_heal`, alimenté de la même façon,
    /// pour les DEUX camps (un ennemi qui se blinde compte comme un allié qui blinde son groupe).
    /// `#[serde(default)]` : un fichier `fight-*.json` persisté avant ce champ reste chargeable,
    /// à `0` (même raison que `xp_gained` ci-dessous).
    #[serde(default)]
    pub total_armor: i64,
    /// Classe de l'allié — roster déclaré par l'utilisateur prioritaire, sinon `breed` du combat
    /// (voir `resolve_ally_class`), sinon `None` (allié pas encore classifié, ou ennemi — les
    /// ennemis n'ont jamais de classe). `None` signifie « pas de portrait à afficher », jamais un
    /// repli inventé.
    pub class_name: Option<String>,
    /// Sexe de l'icône — connu seulement via le roster ; repli `M` sinon (même défaut que le web,
    /// `EntityClassifierService.getGender`, la détection par sort ne donne aucune info de sexe).
    pub gender: Gender,
    /// XP gagnée par CE combattant sur ce combat (0 pour tout ennemi, un monstre n'en gagne
    /// jamais) — miroir de `registerFightXp`/`FightRecord.xp` (`stats-store.service.ts`) : accumulé
    /// depuis `LogEntry::XpGain::character`, jamais recalculé à l'envoi (voir
    /// `build_fight_sync_event`). `#[serde(default)]` : un fichier `fight-*.json` persisté par une
    /// version de l'overlay antérieure à ce champ (voir `fight_store.rs`) reste chargeable, à `0`.
    #[serde(default)]
    pub xp_gained: i64,
    /// Dégâts infligés PAR ce combattant, ventilés par nom de sort puis par élément — miroir de
    /// `FightSpellPayload`/`SpellBreakdownRow` (`stats-store.service.ts`). Alimenté UNIQUEMENT
    /// depuis `LogEntry::Damage` (pas les soins, voir `build_fight_sync_event` pour la doc de ce
    /// choix) — `#[serde(default)]` même raison que `xp_gained` ci-dessus.
    #[serde(default)]
    pub spells: HashMap<String, HashMap<String, i64>>,
    /// Soins PRODUITS par ce combattant, ventilés par nom de sort puis par élément — même forme
    /// que `spells` ci-dessus (c'est ce qui permet à l'UI comme à un futur envoi serveur de les
    /// traiter par le même chemin), miroir de `healSourceMap` (`stats-store.service.ts`, qui
    /// ventile déjà les soins par source côté web). Alimenté depuis `LogEntry::Heal`, dont le
    /// parser résout l'`attacker` avec une cascade PROPRE aux soins (`selfFallback: true`,
    /// `riposteFallback: false` — un passif de soin non rattaché à un sort récent se crédite à sa
    /// cible, pas au dernier lanceur venu, voir `resolveEffectTail`). `#[serde(default)]` même
    /// raison que `xp_gained`.
    #[serde(default)]
    pub heal_spells: HashMap<String, HashMap<String, i64>>,
    /// Armure DONNÉE par ce combattant, même ventilation (sort → élément → montant) que `spells`
    /// et `heal_spells` — miroir d'`armorSourceMap` (`stats-store.service.ts`). L'élément vaut
    /// TOUJOURS `"Inconnu"` : une ligne « X: N Armure (Source) » ne porte jamais de tag
    /// élémentaire, contrairement à une ligne PV (le web passe exactement de même `'Inconnu'` en
    /// dur à `addStatAmount` pour ce cas). La dimension est gardée quand même pour que les trois
    /// ventilations partagent une seule forme, un seul chemin d'agrégation et un seul payload.
    /// `#[serde(default)]` même raison que `xp_gained`.
    #[serde(default)]
    pub armor_spells: HashMap<String, HashMap<String, i64>>,
    /// Les mêmes ventilations, tour par tour — voir [`TurnSpells`]. `#[serde(default)]` même
    /// raison que `xp_gained`.
    #[serde(default)]
    pub turn_spells: TurnSpells,
    /// Ce combattant a-t-il été mis KO au moins une fois DANS ce combat — alimenté par
    /// `LogEntry::EnemyDefeated` (voir `SessionState::apply`, cas `EnemyDefeated`), qui malgré son
    /// nom couvre aussi bien "X est KO !" (réservé aux alliés, `KO_RE`) que "X est hors-combat !"
    /// (diffusé à tout combattant, `HORS_COMBAT_RE`) — voir `log-parser.ts`. Ne redevient JAMAIS
    /// `false` une fois posé (pas de suivi de "ressuscité en plein combat" ici). Sert à
    /// l'affichage (portrait grisé, `overlay-ui::panels::combat`) **et** à la synchro depuis le
    /// 2026-09-17 : `build_fight_sync_event` le lit en complément de `resolved_enemies`/
    /// `fled_names` pour remplir `FightParticipantPayload::defeated`, seul moyen de transmettre
    /// l'état KO d'un combattant restauré après un redémarrage en plein combat (`restore_fight`
    /// repart d'un `resolved_enemies` vide, alors que ce champ-ci est persisté par `fight_store`).
    /// `#[serde(default)]` même raison que `xp_gained` ci-dessus (champ ajouté après coup).
    #[serde(default)]
    pub is_ko: bool,
    /// Sorts lancés par ce combattant pendant son DERNIER tour, dans l'ordre du log — la donnée du
    /// bloc « ligne de sorts » du panneau Combat (`overlay-ui::panels::combat_spell_block`, spec
    /// validée en artefact les 11-12 sept. 2026). Vidé au premier sort d'un NOUVEAU tour de ce
    /// combattant (voir `SessionState::apply`, cas `SpellCast`, et `FightWorking::
    /// register_fight_turn` : c'est le changement d'acteur qui signale un nouveau tour, jamais un
    /// compteur) — aucun historique au-delà du tour courant, décision utilisateur explicite.
    /// Alimenté pour TOUT combattant connu du combat, allié comme ennemi (les ennemis depuis le
    /// 13 sept. 2026 : la vue Ennemis a son propre bloc, voir `last_enemy_caster`) ; borné à
    /// `MAX_LAST_TURN_CASTS`. Limite héritée de `register_fight_turn` : deux instances HOMONYMES
    /// (deux Grokoko) qui jouent l'une après l'autre sans AUCUNE ligne entre elles sont fusionnées
    /// sur un seul siège — les sorts de la seconde s'ajoutent à la liste de la première (test
    /// `deux_homonymes_consecutifs_sont_fusionnes_sur_un_siege`). Depuis le 13 sept. 2026, la fin
    /// de tour d'un personnage du joueur (`LogEntry::TurnEnded`, même pour un tour passé sans sort)
    /// lève cette ambiguïté : voir `FightWorking::end_own_turn`. `#[serde(default)]` même raison que `xp_gained`
    /// (champ ajouté après coup, fichiers `fight-*.json` antérieurs encore lisibles).
    #[serde(default)]
    pub last_turn_casts: Vec<SpellCastRecord>,
    /// Numéro du tour (`FightWorking::turn_count`, démarre à 1) auquel `last_turn_casts` se
    /// rapporte — `0` tant que ce combattant n'a lancé aucun sort. Purement informatif pour l'UI
    /// (jamais utilisé pour décider d'une remise à zéro, voir `last_turn_casts`).
    #[serde(default)]
    pub last_turn: i64,
    /// `breed` BRUT de la ligne de jointure `[_FL_]` (voir `LogEntry::FighterJoined::breed`) — pour
    /// un ennemi, c'est l'identifiant du monstre, la clé du référentiel `assets/monster-spells.json`
    /// (`overlay_engine::spells::MonsterSpellIndex`, `breedId`) ; pour un allié, l'id de classe
    /// déjà interprété par `class_name` (gardé tel quel, sans autre usage). `None` pour un combat
    /// restauré par `fight_store` depuis un fichier antérieur à ce champ (13 sept. 2026) : la
    /// résolution des sorts de ce combat retombe alors sur le nom seul — jamais un échec de
    /// chargement, `#[serde(default)]` comme les autres champs ajoutés après coup.
    #[serde(default)]
    pub breed: Option<i64>,
}

/// Borne haute de `FighterDamage::last_turn_casts` — un tour Wakfu réel dépasse rarement une
/// dizaine de sorts ; au-delà de cette borne, les sorts suivants du même tour sont ignorés plutôt
/// que de laisser un log pathologique (boucle de sorts sans changement d'acteur) grossir la
/// structure persistée sans limite.
pub const MAX_LAST_TURN_CASTS: usize = 32;

/// Un sort lancé — une entrée de `FighterDamage::last_turn_casts`. `spell` est le nom BRUT du log
/// (`LogEntry::SpellCast::spell`, suffixe « (Critiques) » déjà retiré par le parser et porté par
/// `critical`) : la résolution vers une icône (nom normalisé + classe du lanceur → référentiel
/// `assets/spells.json`) est faite à l'affichage, voir `overlay_engine::spells::SpellIndex`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpellCastRecord {
    pub spell: String,
    pub critical: bool,
}

/// Cascade de classe/sexe d'un allié CONFIRMÉ (`is_controlled_by_ai == false`) — miroir de
/// `EntityClassifierService.getDetectedClass`/`getGender` restreint à ce qu'`overlay-engine` sait
/// dériver seul (roster déclaré, sinon `breed` déterministe de ce combat) : roster prioritaire,
/// sinon `breed`, sinon aucune classe. Ne jamais appeler pour un ennemi — `breed` n'y est pas
/// déterministe (voir `class_breed.rs`).
fn resolve_ally_class(
    name: &str,
    breed: i64,
    roster: Option<&RosterIndex>,
) -> (Option<String>, Gender) {
    if let Some(character) = roster.and_then(|r| r.find(name)) {
        return (Some(character.class_name.clone()), character.gender);
    }
    (class_for_breed(breed).map(str::to_string), Gender::M)
}

/// `Serialize`/`Deserialize` : voir `FighterDamage` — c'est la forme exacte persistée par
/// `fight_store::save_fight`/`load_ongoing_fights` (un fichier par combat encore `ongoing`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FightSnapshot {
    pub fight_id: i64,
    pub ongoing: bool,
    /// `None` tant que le combat est en cours.
    pub result: Option<FightResult>,
    /// Dans l'ordre d'arrivée des `FighterJoinedEntry` — stable pour l'affichage, pas trié par
    /// dégâts (l'UI trie elle-même si besoin, voir §9 du plan).
    pub fighters: Vec<FighterDamage>,
    /// Miroir de `FightWorking::started_at_ms` (voir sa doc pour l'incident réel du 2026-09-04
    /// qu'ajouter ce champ corrige) — seule raison d'être de ce champ : permettre à `restore_fight`
    /// de restaurer un horodatage de départ fidèle après un redémarrage, plutôt que de retomber sur
    /// l'epoch. `#[serde(default)]` : un fichier `fight-*.json` persisté avant ce champ reste
    /// lisible (repli `0`, seulement pour un combat déjà en vol au moment de la mise à jour).
    #[serde(default)]
    pub started_at_ms: i64,
    /// Index (dans `fighters`) du dernier ALLIÉ à avoir lancé un sort — l'allié que la sélection
    /// automatique du bloc « ligne de sorts » suit tant que l'utilisateur n'en épingle pas un autre
    /// (voir `FighterDamage::last_turn_casts`). `None` tant qu'aucun allié n'a lancé de sort ; un
    /// lanceur ennemi ne le modifie jamais. `#[serde(default)]` même raison que `started_at_ms`.
    #[serde(default)]
    pub last_ally_caster: Option<usize>,
    /// Pendant de `last_ally_caster` pour la vue Ennemis (13 sept. 2026) : index du dernier ENNEMI
    /// à avoir lancé un sort, que le bloc suit en vue Ennemis. `None` tant qu'aucun ennemi n'a
    /// lancé de sort ; un lanceur allié ne le modifie jamais. Un ennemi mis KO garde son point
    /// jusqu'au prochain lancer ennemi, comme un allié KO garde le sien. `#[serde(default)]`.
    #[serde(default)]
    pub last_enemy_caster: Option<usize>,
}

/// `Serialize`/`Deserialize` (2026-09-17) : la bande Récap de l'overlay persiste les totaux de SA
/// session (`overlay_ui::recap_session`, un JSON à côté des `fight-*.json`) pour les reprendre
/// après un redémarrage. `#[serde(default)]` : un fichier écrit avant un champ reste chargeable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionTotals {
    pub kamas_gained: i64,
    pub kamas_lost: i64,
    pub xp_gained: i64,
    pub loot_count: i64,
    pub fights_won: i64,
    pub fights_lost: i64,
    /// Challenges réussis **de toute la session**, tous combats confondus (2026-09-16) — le
    /// pendant de `FightSnapshot::challenges_passed`, qui ne compte que ceux d'UN combat.
    ///
    /// Deux compteurs et non un total dérivé de `fights` : `MAX_TRACKED_FIGHTS` purge les combats
    /// terminés les plus anciens, un total recalculé à la volée diminuerait donc en cours de
    /// session. Même raison que `fights_won`/`fights_lost`, accumulés ici pour la même raison.
    ///
    /// **Compté même sans `fightId` résolu** (le parser n'en rattache pas toujours un), miroir
    /// exact du web : `StatsStoreService.challengesPassed`/`challengesFailed` s'incrémentent sur
    /// TOUTE ligne de challenge, indépendamment de `Fight.challengesPassed`/`Failed`, qui eux
    /// exigent un combat.
    pub challenges_passed: i64,
    /// Challenges échoués de toute la session — voir [`Self::challenges_passed`].
    pub challenges_failed: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LootItem {
    pub time: String,
    pub item: String,
    pub quantity: i64,
}

/// Lot d'objets accumulés pendant une fenêtre d'extraction de pacte — voir
/// `SessionState::pending_pact_batch`. Miroir de `pendingPactBatch` (`stats-store.service.ts`),
/// à une différence de structure près : un `Vec` plutôt qu'une table de hachage, pour garder
/// l'ORDRE DE RAMASSAGE des objets (le `Map` JS le garde nativement). Cet ordre est celui des
/// lignes envoyées au serveur (`pact_extraction_items.line_index`, clé d'une correction d'objet
/// homonyme côté web) — une table de hachage Rust le rendrait arbitraire d'une exécution à
/// l'autre. La signature, elle, trie de toute façon (voir `pact_extraction_signature`).
#[derive(Debug, Clone, PartialEq)]
struct PactBatch {
    /// `(clé de fusion — nom en minuscules, nom d'origine, quantité cumulée)`.
    items: Vec<(String, String, i64)>,
    /// Heure brute du PREMIER objet du lot : c'est elle qui date l'extraction (miroir de
    /// `pendingPactBatch.firstTime`), pas celle du WALKON qui a ouvert la fenêtre.
    first_time: String,
}

/// Nombre d'objets ramassés gardés en mémoire pour l'affichage (§9 : « Alertes de drop » — ici
/// juste un historique court, pas encore les alertes elles-mêmes).
const RECENT_LOOT_CAPACITY: usize = 20;

/// Combats gardés en mémoire au maximum (voir doc de module, multi-compte) — purge du plus ancien
/// combat **terminé** (jamais un combat `ongoing`) quand dépassé. Borne la mémoire sur une longue
/// session sans jamais perdre un combat actif, même avec plusieurs personnages en parallèle.
const MAX_TRACKED_FIGHTS: usize = 20;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionSnapshot {
    pub totals: SessionTotals,
    /// Tous les combats suivis cette session (en cours ou terminés, voir `MAX_TRACKED_FIGHTS`),
    /// triés par `fight_id` croissant — proxy simple d'ordre chronologique. En multi-compte,
    /// plusieurs entrées peuvent être `ongoing` simultanément (un `fight_id` par personnage en
    /// combat) : ne JAMAIS supposer qu'un seul combat est actif à la fois, voir
    /// `fight_for_character`.
    pub fights: Vec<FightSnapshot>,
    /// Plus récent en dernier.
    pub recent_loot: Vec<LootItem>,
}

impl SessionSnapshot {
    /// Combat auquel participe ce personnage, en tant qu'ALLIÉ — `overlay-ui` s'en sert pour
    /// choisir quoi afficher dans la fenêtre overlay ancrée sur SA fenêtre de jeu (le nom de
    /// personnage vient du titre de fenêtre, `"<Personnage> - WAKFU"`). Normalise via
    /// `normalize_wakfu_name` (accents/casse/apostrophes), même règle que le roster. Préfère un
    /// combat `ongoing` à un combat déjà terminé si jamais plusieurs correspondaient — et, parmi
    /// plusieurs `ongoing`, le PLUS RÉCENT (`fights` est trié par `fight_id` croissant) : un
    /// personnage n'est que dans un seul combat à la fois, un plus ancien encore `ongoing` est un
    /// fantôme (voir `SessionState::abandon_fight`, 2026-09-13 — avant ce correctif, `find` prenait
    /// le plus ANCIEN, et le panneau Combat restait figé sur un combat d'entraînement orphelin
    /// pendant que les vrais combats défilaient) ; `None` si ce personnage n'a encore rejoint aucun
    /// combat cette session.
    pub fn fight_for_character(&self, character_name: &str) -> Option<&FightSnapshot> {
        let key = normalize_wakfu_name(character_name);
        let matches = || {
            self.fights.iter().filter(|fight| {
                fight
                    .fighters
                    .iter()
                    .any(|f| f.is_ally && normalize_wakfu_name(&f.name) == key)
            })
        };
        matches()
            .rfind(|fight| fight.ongoing)
            .or_else(|| matches().next_back())
    }
}

/// Un "siège" de la file d'initiative d'un combat — miroir de `InitiativeSeat`/`resolveNextActor`
/// (`stats-store.service.ts`) : mémorise l'ORDRE DE JEU réel (fixe pour toute la durée d'un combat
/// Wakfu, propriété du tour par tour) pour pouvoir distinguer PLUSIEURS combattants qui partagent
/// EXACTEMENT le même nom (pack du même monstre — retour utilisateur 2026-09-02 : « il n'y a que
/// quatre monstres qui sont toujours affichés, pas plus » sur des combats qui en affichent
/// visiblement bien plus). Le log ne relie JAMAIS une ligne de dégâts/soin à un `fighterId` précis
/// (seule la ligne de jointure `[_FL_]` le porte, voir `FighterJoinedEntry`) — voir
/// `FightWorking::resolve_next_actor` pour le mécanisme complet.
///
/// `fighter_index` pointe DIRECTEMENT vers la ligne du combattant concerné dans
/// `FightSnapshot::fighters` — plus simple que la clé de chaîne synthétique "Nom#i" du web, qui
/// n'existe là-bas que parce que `StatsStoreService` agrège AUSSI par sort/tour dans des `Map` à
/// clé texte (`attackerMap`, `healSourceMap`...), un besoin que ce module (de simples totaux par
/// combattant, pas de détail par sort) n'a pas.
#[derive(Debug)]
struct InitiativeSeat {
    fighter_index: usize,
    name: String,
    /// Nombre de tours consécutifs sautés (ce siège attendu n'a pas rejoué) sans avoir rejoué
    /// depuis — à 2, considéré définitivement hors rotation (probablement mort/parti).
    consecutive_skips: u8,
    /// `true` dès que ce siège est sorti de la rotation — ignoré par la recherche du prochain
    /// siège, mais jamais retiré du tableau (les index des autres sièges doivent rester stables).
    retired: bool,
}

/// État de travail d'un combat en cours de suivi — la partie mutable (`fighter_index`) reste
/// interne à `SessionState`, jamais exposée : `snapshot()` n'en extrait que le `FightSnapshot`
/// immuable.
#[derive(Debug)]
struct FightWorking {
    snapshot: FightSnapshot,
    /// TOUTES les lignes de `snapshot.fighters` partageant ce nom, dans l'ordre de jonction —
    /// plusieurs entrées possibles depuis que deux combattants homonymes ne sont plus fusionnés
    /// (voir `InitiativeSeat` et `resolve_next_actor`). Propre à CE combat (plus de notion de
    /// « combat courant » à vider/recréer, chaque `fight_id` a son propre index depuis sa
    /// création).
    fighter_index: HashMap<String, Vec<usize>>,
    /// Noms de combattants (normalisés en minuscules) déjà "résolus" — vaincus explicitement
    /// (`EnemyDefeated`) ou en fuite (`EnemyFled`) — voir le filet de rattrapage de `apply` pour
    /// `CombatEnd`. Malgré son nom, ce set contient **aussi des alliés** : `EnemyDefeated` couvre
    /// « X est KO ! » (réservé aux alliés) autant que « X est hors-combat ! » (voir la doc de
    /// `FighterDamage::is_ko`), et `build_fight_sync_event` s'appuie dessus pour les deux camps.
    /// Seul le filet de rattrapage de `CombatEnd` reste réservé aux ennemis (une victoire n'a
    /// jamais mis un allié KO). Miroir simplifié de `FightWorking.defeatedNames`/`fledNames`
    /// (`stats-store.service.ts`) : pas de comptage PAR INSTANCE comme `defeatedInstanceCounts`
    /// côté web — un nom marqué résolu l'est pour TOUTES ses instances d'un coup. Écart assumé,
    /// hors périmètre de ce portage (qui couvre l'attribution des dégâts/soins, pas le comptage de
    /// victoires par instance du panneau Suivi) : au pire, un deuxième combattant homonyme jamais
    /// explicitement vaincu ne sera pas crédité une deuxième fois par le filet de rattrapage.
    resolved_enemies: std::collections::HashSet<String>,
    /// `fighterId` (voir `LogEntry::FighterJoined`) de chaque combattant qui a déjà sa ligne dans
    /// `snapshot.fighters` — miroir de `FightWorking.fighterIdsSeen` côté web
    /// (`registerFighterJoin`, `stats-store.service.ts`), **oublié dans le portage jusqu'au
    /// 2026-09-14**. Le client réémet `[_FL_] … join the fight` pour un même combattant au fil du
    /// combat (placement, affectation d'un `obstacleId`, resynchronisation — et deux clients qui
    /// observent le même combat l'écrivent chacun) : sans ce filtre, chaque réémission créait une
    /// LIGNE de plus pour le même personnage, que la file d'initiative prenait ensuite pour un
    /// homonyme distinct — au deuxième tour, ses dégâts partaient sur cette ligne fantôme, et le
    /// panneau Combat affichait « Sagittarius Caecus » deux fois avec les totaux répartis (retour
    /// utilisateur, capture à l'appui, combat à six personnages sur deux clients). Un
    /// `fighterId` déjà vu ne crée jamais de ligne ; le siège d'initiative distingue toujours les
    /// VRAIS homonymes (pack du même monstre : un `fighterId` chacun). Pas persisté par
    /// `fight_store` : après un redémarrage en plein combat, ce sont les jetons de
    /// `pending_restored_joins` qui absorbent les jointures rejouées — et elles y inscrivent leur
    /// `fighterId`, pour que les suivantes du même combattant soient reconnues ici.
    fighter_ids_seen: std::collections::HashSet<i64>,
    /// File d'initiative de ce combat — voir `InitiativeSeat`/`resolve_next_actor`.
    initiative_seats: Vec<InitiativeSeat>,
    /// Index (dans `initiative_seats`) du prochain siège attendu à jouer.
    initiative_cursor: usize,
    /// Dernier acteur (nom brut) ayant lancé un sort — un même acteur qui enchaîne plusieurs sorts
    /// DANS LE MÊME TOUR ne doit pas faire avancer la file une deuxième fois (voir
    /// `register_fight_turn`). Remis à `None` par `end_own_turn` (13 sept. 2026) : la fin de tour
    /// d'un personnage du joueur (`LogEntry::TurnEnded`) prouve qu'un tour allié s'est écoulé
    /// depuis ce sort, même muet — le prochain lanceur, fût-il homonyme du précédent, ouvre un
    /// nouveau tour et se résout par la file d'initiative, jamais par ce raccourci.
    last_turn_actor: Option<String>,
    /// Dernier siège résolu pour un nom donné (voir `resolve_next_actor`) — c'est CE siège qui
    /// reçoit les dégâts/soins d'une ligne dont l'attaquant porte ce nom, jusqu'au prochain sort
    /// lancé par ce même nom (miroir de `lastResolvedSeatByName`).
    last_resolved_seat_by_name: HashMap<String, usize>,
    /// Nombre de tours du combat — miroir de `Fight.turnCount`/`registerFightTurn`
    /// (`stats-store.service.ts`), démarre à `1` comme côté web. Alimente `FightPayload::turns`
    /// (L5, §7.1). Incrémenté par `register_fight_turn` quand un siège déjà vu dans
    /// `turn_seats_seen` rejoue (le tour a bouclé).
    turn_count: i64,
    /// Sièges (index dans `initiative_seats` via leur `fighter_index`, PAS des noms comme côté web
    /// — voir doc de `InitiativeSeat`) ayant déjà joué au cours du tour courant — miroir de
    /// `turnSeatsSeen` (`stats-store.service.ts`) : un siège qui rejoue alors qu'il a déjà joué ce
    /// tour-ci signale que le tour a bouclé (voir `register_fight_turn`).
    turn_seats_seen: std::collections::HashSet<usize>,
    /// Noms (minuscules) identifiés comme une invocation de CE combat (`FighterJoinedEntry::
    /// summoned_by`) — miroir de `FightWorking.summonNames` (`stats-store.service.ts`) : jamais de
    /// ligne dans `snapshot.fighters` (voir `apply`, cas `FighterJoined`), jamais crédité en
    /// dégâts/soin (voir `fighter_mut`). Wakfu logue TOUJOURS une invocation avec
    /// `isControlledByAI: true`, quel que soit le camp réel de son invocateur — sans ce filtre, une
    /// invocation alliée (mécanisme, totem...) s'affiche à tort côté ennemis, voir la doc de module
    /// et le retour utilisateur 2026-09-02 (captures d'écran à l'appui : « Balise de Contact »,
    /// mécanisme allié, listé côté ennemis).
    summon_names: std::collections::HashSet<String>,
    /// Noms (minuscules) de combattants résolus par une FUITE (`EnemyFled`) — allié compris, comme
    /// `resolved_enemies` dont c'est un sous-ensemble (voir `mark_resolved`) : sert uniquement à
    /// distinguer `defeated`/`fled` au moment de construire `FightParticipantPayload` (L5, §7.1),
    /// `resolved_enemies` seul ne le permettant pas (les deux causes de résolution y sont
    /// fusionnées, voir sa doc). Perdu si l'overlay redémarre en cours de combat (`restore_fight`
    /// ne le reconstruit pas, comme le reste de l'état d'attribution) — un ennemi déjà fui avant un
    /// redémarrage serait alors compté `defeated` plutôt que `fled` s'il se trouve aussi
    /// implicitement résolu par le filet de rattrapage : écart mineur assumé, cohérent avec les
    /// autres pertes déjà documentées de `restore_fight`.
    fled_names: std::collections::HashSet<String>,
    /// Budget de lignes `FighterJoined` encore "attendues comme déjà connues" pour un combat
    /// RESTAURÉ (voir `restore_fight`) — vide (`HashMap::new()`) pour un combat découvert
    /// normalement, jamais alimenté ailleurs. Compte, par nom exact, combien de combattants de
    /// `snapshot.fighters` restaient à "reconnaître" dans le rattrapage qui suit une restauration :
    /// tant qu'il reste un jeton pour `name`, la ligne `[_FL_]` rejouée pendant ce rattrapage
    /// (`ApplyContext::in_initial_sweep`) est la même que celle qui avait déjà produit la ligne
    /// restaurée (`wakfu.log` non rotaté pendant l'arrêt — voir la doc de `fight_store.rs`) : elle
    /// consomme un jeton au lieu d'appeler `upsert_fighter`, qui dupliquerait sinon ce combattant
    /// (bug réel, retour utilisateur 2026-09-04). Une fois le budget d'un nom épuisé — ou hors
    /// rattrapage, ou pour un combat jamais restauré — toute jointure de ce nom est une VRAIE
    /// nouvelle instance (homonyme réel, ou combat rotaté-donc-neuf pour ce nom) et suit le chemin
    /// normal, comme avant ce correctif.
    pending_restored_joins: HashMap<String, usize>,
    /// Combat SUSPENDU par une coupure du client (voir `SessionState::suspend_all_ongoing_fights`,
    /// 2026-09-13) : marqué terminé sans résultat, mais prêt à être ROUVERT si le personnage y
    /// revient — Wakfu remet un joueur reconnecté dans son combat, et rejoue alors toutes les
    /// lignes `[_FL_]` de ce combat. Tant que ce drapeau est levé, ces jointures rejouées consomment
    /// le budget `pending_restored_joins` (regarni à la suspension) au lieu de dupliquer les
    /// combattants — même mécanisme qu'un combat restauré depuis `fight_store`, hors rattrapage.
    suspended: bool,
    /// Instant (ms, époque Unix) de la toute première jonction de ce combat — voir
    /// `LogDateTracker::full_timestamp_ms`. Base de `FightPayload::started_at`/`duration_ms`.
    /// Persisté dans `FightSnapshot::started_at_ms` (voir sa doc) pour que `restore_fight` le
    /// récupère fidèlement après un redémarrage — **avant le correctif du 2026-09-04, ce champ
    /// n'existait PAS côté `FightSnapshot`** : `restore_fight` retombait alors sur `0` (epoch 1970),
    /// documenté ici à tort comme "sans conséquence pratique". En réalité, un combat restauré finit
    /// TOUJOURS par recevoir sa ligne `CombatEnd` à un instant bien postérieur à l'epoch, donnant un
    /// `duration_ms` de plusieurs dizaines d'années en millisecondes — bien au-delà de la colonne
    /// Postgres `integer` (32 bits) qui le reçoit côté serveur. Résultat vécu en conditions réelles :
    /// exception non gérée (500 générique, `error code: 1101` Cloudflare) sur CE combat, qui
    /// bloquait la synchronisation de tout le lot envoyé avec lui (jusqu'à 50 événements, voir
    /// `MAX_HISTORY_BATCH` côté serveur) — pas seulement le combat fautif, puisque l'ancienne
    /// file d'envoi (retirée le 2026-11-29) envoyait un lot en un seul `POST`. Un fichier `fight-*.json` déjà
    /// persisté par une version antérieure de l'overlay (donc sans ce champ) reste lisible grâce à
    /// `#[serde(default)]` sur `FightSnapshot::started_at_ms` — repli sur `0`, cas transitoire qui
    /// ne peut plus survenir que pour un combat déjà en vol au moment de la mise à jour.
    started_at_ms: i64,
    /// Butin ramassé PENDANT ce combat (nom, quantité) — jamais un objet déjà classé "achat" (voir
    /// le filet purchase de `SessionState::apply`) : distinct de `SessionState::recent_loot`
    /// (fenêtre glissante d'affichage, tous combats confondus) et non affiché par L2, seulement
    /// utile à `FightPayload::loot` (L5). **Une seule entrée par nom d'objet** : `SessionState::
    /// apply` fusionne (somme des quantités) plutôt que d'empiler une entrée par ramassage brut —
    /// sans quoi un objet lâché par plusieurs monstres du même combat finissait en plusieurs lignes
    /// dans `FightPayload::loot` au lieu d'une seule ligne totalisée, contrairement à l'affichage
    /// du client web (qui agrège en lisant directement `wakfu.log`).
    loot: Vec<(String, i64)>,
    /// Kamas gagnés PENDANT ce combat — voir `FightPayload::kamas_gained`. Accumulation directe
    /// sur le `fight_id` porté par `LogEntry::KamaGain`, plus simple que le mécanisme "en attente
    /// jusqu'au prochain combat-end" de `pendingFightKamas` côté web (utile là-bas seulement parce
    /// que son fightId n'est jamais fiable à cet endroit précis du pipeline TS) : ici
    /// `LogEntry::KamaGain::fight_id` vient déjà résolu par le parser vendu, l'attribution directe
    /// suffit.
    kamas_gained: i64,
    /// XP gagnée PENDANT ce combat, TOUS participants confondus — voir `FightPayload::xp_gained`
    /// (total, distinct de la ventilation par participant portée par `FighterDamage::xp_gained`).
    /// Miroir de `record.xp.reduce((sum, row) => sum + row.amount, 0)` (`HistorySyncService.
    /// enqueueFight`), où `record.xp` n'est alimenté QUE par `registerFightXp` — donc seulement les
    /// `LogEntry::XpGain` dont le `character` a réellement rejoint CE combat (voir
    /// `SessionState::apply`, cas `XpGain`) ; jamais un nom inconnu de ce combat, même si son
    /// `fight_id` s'y résout (fightId mal résolu, combat concurrent).
    xp_gained_total: i64,
    /// Heure brute (`HH:MM:SS,mmm`) de la ligne `CombatEnd` de CE combat, et son équivalent en
    /// horodatage complet (ms) — capturés une seule fois à sa fin, `None` tant qu'il est `ongoing`.
    /// Nécessaires pour recalculer la signature/le payload d'un combat déjà terminé s'il devient
    /// SIBLING d'un run de donjon découvert par un combat plus récent (voir `dungeon_run.rs`,
    /// `SessionState::resolve_dungeon_assignment`) : sans ces deux valeurs, impossible de rebâtir
    /// fidèlement son `SyncEvent` (même `started_at`/`duration_ms`/signature qu'à l'origine) une
    /// seconde fois, longtemps après que la ligne `CombatEnd` d'origine a été traitée.
    ended_at_time: Option<String>,
    ended_at_ms: Option<i64>,
    challenges_passed: i64,
    challenges_failed: i64,
}

impl FightWorking {
    /// Nombre d'instances CONNUES (rejointes via `[_FL_]`) portant ce nom — miroir de
    /// `countNameInstances` (restreint aux ennemis/alliés de CE combat, notre `fighter_index` ne
    /// contient déjà qu'eux).
    fn count_name_instances(&self, name: &str) -> usize {
        self.fighter_index.get(name).map_or(0, Vec::len)
    }

    /// Miroir de `registerFightTurn` (`stats-store.service.ts`) — voir sa doc pour le
    /// raisonnement complet, comptage de tours (`turnSeatsSeen`/`fight.turnCount` côté web)
    /// compris : alimente `FightPayload::turns` (L5, §7.1) en plus de l'attribution des
    /// dégâts/soins par siège.
    ///
    /// Renvoie le siège résolu pour cet acteur (index dans `snapshot.fighters`) et si ce sort
    /// OUVRE un nouveau tour de cet acteur (`true`) ou prolonge le tour en cours (`false`, même
    /// acteur qu'au sort précédent) — c'est ce signal que `SessionState::apply` utilise pour
    /// remettre à zéro `FighterDamage::last_turn_casts`. `None` si l'acteur n'est aucun combattant
    /// connu de ce combat (nom jamais rejoint, invocation — voir `summon_names`) : le tour est tout
    /// de même enregistré pour la file d'initiative, comme avant, mais rien ne doit être crédité à
    /// un combattant au hasard (le repli « index 0 » de `resolve_next_actor` n'est acceptable que
    /// pour l'attribution des dégâts, déjà documentée comme telle).
    fn register_fight_turn(&mut self, actor: &str) -> Option<(usize, bool)> {
        let known = self.count_name_instances(actor) > 0;
        // Le raccourci « même acteur = même tour » ci-dessous est la limite documentée de
        // `FighterDamage::last_turn_casts` (deux homonymes consécutifs fusionnés) ; `end_own_turn`
        // le désarme dès qu'une fin de tour alliée a été vue entre les deux sorts.
        if self.last_turn_actor.as_deref() == Some(actor) {
            // Même tour en cours (plusieurs sorts d'affilée par le même acteur).
            let seat = self.last_resolved_seat_by_name.get(actor).copied()?;
            return known.then_some((seat, false));
        }
        let seat_fighter_index = self.resolve_next_actor(actor);
        self.last_turn_actor = Some(actor.to_string());
        self.last_resolved_seat_by_name
            .insert(actor.to_string(), seat_fighter_index);

        // Un siège qui rejoue alors qu'il a déjà joué ce tour-ci signale que le tour a bouclé —
        // miroir exact de `turnSeatsSeen` côté web.
        if self.turn_seats_seen.contains(&seat_fighter_index) {
            self.turn_count += 1;
            self.turn_seats_seen.clear();
        }
        self.turn_seats_seen.insert(seat_fighter_index);
        known.then_some((seat_fighter_index, true))
    }

    /// Frontière de tour (13 sept. 2026, ajout local sans équivalent web) : un personnage du joueur
    /// vient de finir son tour (`LogEntry::TurnEnded`). Les combattants alternent allié/ennemi dans
    /// la file d'initiative (règle du jeu) : le prochain sort ouvre donc forcément un nouveau tour,
    /// y compris s'il porte le même nom que le dernier lanceur — deux Grokoko de part et d'autre
    /// d'un tour allié passé sans sort étaient jusqu'ici fusionnés sur un siège, faute de toute
    /// ligne entre leurs sorts. Seul `last_turn_actor` est désarmé : la file, le curseur et le
    /// dernier siège par nom (attribution des dégâts) restent tels quels, `resolve_next_actor`
    /// fait le reste (siège homonyme suivant, ou retour au même siège avec un nouveau tour si le
    /// nom n'a qu'une instance). Le cas restant, indécidable depuis le log, est deux homonymes
    /// consécutifs dont l'allié intercalé est KO (le jeu saute son tour, aucune ligne).
    fn end_own_turn(&mut self) {
        self.last_turn_actor = None;
    }

    /// Miroir de `resolveNextActor` (`stats-store.service.ts`) — voir sa doc détaillée côté web
    /// pour le raisonnement complet (limite résiduelle irréductible comprise : deux instances
    /// homonymes dont l'une termine son tour exactement quand l'autre commence, sans aucun autre
    /// acteur entre les deux, sont fusionnées sur le même siège — rien dans le log ne permet de
    /// distinguer ce cas d'un deuxième sort de la même instance dans son propre tour). Reproduit à
    /// l'identique sur le fond, adapté sur la forme : un siège pointe directement vers une ligne de
    /// `FightSnapshot::fighters` plutôt qu'une clé de chaîne synthétique (voir doc d'
    /// `InitiativeSeat`).
    fn resolve_next_actor(&mut self, name: &str) -> usize {
        let instance_count = self.count_name_instances(name).max(1);
        let seat_count = self.initiative_seats.len();
        let existing_seats_for_name = self
            .initiative_seats
            .iter()
            .filter(|seat| seat.name == name)
            .count();
        // Tant que ce nom n'a pas encore autant de sièges que d'instances connues, la recherche ne
        // boucle PAS par la fin de la file (voir doc de `resolveNextActor` côté web pour pourquoi :
        // impossible sinon de savoir si une occurrence plus loin dans la file est une instance déjà
        // vue qui rejoue ou une instance encore jamais vue).
        let allow_wrap = existing_seats_for_name >= instance_count;
        let max_offset = if allow_wrap {
            seat_count
        } else {
            seat_count.saturating_sub(self.initiative_cursor)
        };

        for offset in 0..max_offset {
            let idx = (self.initiative_cursor + offset) % seat_count;
            if self.initiative_seats[idx].retired || self.initiative_seats[idx].name != name {
                continue;
            }

            for skip_offset in 0..offset {
                let skipped_idx = (self.initiative_cursor + skip_offset) % seat_count;
                if self.initiative_seats[skipped_idx].retired {
                    continue;
                }
                self.initiative_seats[skipped_idx].consecutive_skips += 1;
                if self.initiative_seats[skipped_idx].consecutive_skips >= 2 {
                    self.initiative_seats[skipped_idx].retired = true;
                }
            }

            self.initiative_seats[idx].consecutive_skips = 0;
            self.initiative_cursor = (idx + 1) % seat_count;
            return self.initiative_seats[idx].fighter_index;
        }

        // Aucun siège actif existant pour ce nom (dans la plage de recherche autorisée) : associe
        // un nouveau siège à la prochaine instance CONNUE de ce nom pas encore assise. Repli sur la
        // DERNIÈRE instance connue si toutes le sont déjà (ne devrait pas arriver en pratique —
        // plus de sièges demandés pour ce nom que d'instances jamais rejointes, ex. une jointure
        // manquée en tout début de lecture) plutôt que de paniquer sur un index hors limites.
        let known = self.fighter_index.get(name).cloned().unwrap_or_default();
        let fighter_index = known
            .get(existing_seats_for_name)
            .or_else(|| known.last())
            .copied()
            .unwrap_or(0);

        self.initiative_seats.insert(
            self.initiative_cursor.min(self.initiative_seats.len()),
            InitiativeSeat {
                fighter_index,
                name: name.to_string(),
                consecutive_skips: 0,
                retired: false,
            },
        );
        // Pas de modulo ici (contrairement à la branche "trouvé" ci-dessus) : la file grandit
        // encore pendant la découverte initiale, `initiative_cursor` doit alors simplement suivre
        // la queue au fil des insertions successives.
        self.initiative_cursor += 1;
        fighter_index
    }
}

/// Accumulateur mutable — voir [`SessionSnapshot`] pour la vue immuable qu'il produit.
#[derive(Debug, Default)]
struct SessionState {
    totals: SessionTotals,
    fights: HashMap<i64, FightWorking>,
    recent_loot: Vec<LootItem>,
    /// Reconstruction de date calendaire réelle depuis `LogEntry::LogDateAnchor` — voir
    /// `log_time.rs`. Un seul tracker pour tout `wakfu.log` (flux chronologique unique, voir doc
    /// de module) : une rotation en cours de session pose simplement un nouvel ancrage par-dessus,
    /// jamais réinitialisé explicitement (pas plus que `totals`/`recent_loot` ne le sont à une
    /// rotation, voir `Engine::state_initialized`).
    date_tracker: LogDateTracker,
    /// Perte de kamas en attente d'un ramassage corrélé (fenêtre `PURCHASE_WINDOW_MS`) — miroir de
    /// `pendingPurchase` (`stats-store.service.ts`) : `(montant, heure du jour en ms)`. Volontairement
    /// PAS scopé à un combat : un achat marchand/HDV n'est jamais un événement de combat, même si un
    /// combat est actif en parallèle sur un autre personnage (multi-compte).
    pending_purchase: Option<(i64, i64)>,
    /// Gain de kamas hors combat en attente de confirmation — miroir de `pendingHdvKamaGain`
    /// (`stats-store.service.ts`) : `(montant, heure brute du log, heure du jour en ms)`. Committé
    /// comme récupération de kamas HDV (voir `HDV_KAMAS_SALE_ITEM`) dès que la ligne SUIVANTE
    /// n'est pas l'échange qui l'expliquerait (voir `resolve_pending_hdv_kama_gain`) — la ligne
    /// "Vous avez gagné" d'un échange peut précéder OU suivre de très peu son propre
    /// `TradeCompleted` selon les fichiers observés, d'où cette confirmation à un pas plutôt qu'un
    /// simple regard en arrière (voir `consider_hdv_kama_gain`, qui consulte
    /// `last_trade_completed_at_ms` pour le cas où le trade précède).
    pending_hdv_kama_gain: Option<(i64, String, i64)>,
    /// Horodatage (ms du jour) du dernier `TradeCompleted` traité — miroir de
    /// `lastTradeCompletedAtMs` : permet à `consider_hdv_kama_gain` de reconnaître un gain de kamas
    /// qui vient d'être expliqué par un échange tout juste conclu (cas où le `TradeCompleted`
    /// PRÉCÈDE la ligne de gain).
    last_trade_completed_at_ms: Option<i64>,
    /// Ligne « Vous avez perdu Nx X » en attente d'un ramassage immédiat (fenêtre
    /// `PURCHASE_WINDOW_MS`), signature du cycle de démantèlement d'objet — miroir de
    /// `pendingItemLoss` : `(heure du jour en ms)`. Même rôle que `pending_purchase`, mais pour
    /// exclure du butin de combat seulement, sans rien enregistrer.
    pending_item_loss: Option<i64>,
    /// Instant ([`Self::pact_clock`], ms) au-delà duquel la fenêtre d'extraction de pacte
    /// courante est considérée expirée — posée/prolongée à chaque `InteractiveWalkon` ET à chaque
    /// ramassage qui rejoint le lot (voir `PACT_EXTRACTION_WINDOW_MS`,
    /// `check_pact_window_expiry`). `None` = aucune fenêtre ouverte. Miroir de
    /// `pactWindowExpiresAtMs` — mais sur une horloge qui compte les jours, jamais l'heure du jour
    /// seule (voir `LogClock`).
    pact_window_expires_at_ms: Option<i64>,
    /// L'horloge de la fenêtre de pacte, nourrie de chaque ligne par `check_pact_window_expiry`.
    pact_clock: LogClock,
    /// Objets accumulés depuis l'ouverture de la fenêtre de pacte courante — flushés en un
    /// `SyncEvent` `Pact` dès qu'une ligne arrive après expiration, **jamais forcés en fin de lot**
    /// (contrairement à `pending_hdv_kama_gain`) : une fenêtre de plusieurs minutes peut
    /// légitimement chevaucher deux lots successifs en lecture incrémentale, la couper
    /// prématurément fragmenterait une seule extraction réelle en plusieurs lignes. Miroir de
    /// `pendingPactBatch`.
    pending_pact_batch: Option<PactBatch>,
    /// Combats passés de `ongoing` à terminés SANS ligne `CombatEnd` depuis le dernier lot (voir
    /// `abandon_fight`) — drainé par `Engine::ingest_batch`, qui supprime leur fichier
    /// `fight_store` : `touched_fight_ids` ne connaît que les combats nommés par une entrée du
    /// lot, et un combat abandonné l'est précisément parce qu'aucune ligne ne le nomme plus.
    abandoned_fight_ids: Vec<i64>,
    /// Vrai entre une ligne « Lancement de l'occupation MARKET » et son « On arrête/annule
    /// l'occupation MARKET » (fenêtre de l'Hôtel de vente ouverte) — miroir d'`inMarketOccupation`
    /// (`stats-store.service.ts`). Ne sert QU'À reconnaître un retrait HDV (voir
    /// `last_loot_was_hdv_retrieval`) : le butin de combat et le pacte ne le consultent pas (voir
    /// le cas `MarketOccupation` d'`apply`).
    in_market_occupation: bool,
    /// Heure du jour (ms) de la dernière activité marchand/HDV — ouverture, perte de kamas ou
    /// ramassage pendant la session — miroir de `marketActivityAtMs`. Voir `MARKET_IDLE_MS`.
    market_activity_at_ms: i64,
    /// Le DERNIER `LogEntry::Loot` appliqué est-il la récupération d'un objet que le joueur avait
    /// lui-même mis en vente à l'Hôtel de vente (retour utilisateur 2026-10-05, « Pierre
    /// d'entourage ») ? Posé par `apply` à chaque ligne, lu par `Engine::apply_entry` pour décider
    /// si la watchlist le compte (`Engine::set_track_hdv_retrievals`).
    ///
    /// Un retrait se distingue des autres ramassages par élimination, sur un vrai fichier : session
    /// MARKET active (voir `is_market_occupation_active`), **aucune** perte de kamas juste avant
    /// (sinon c'est un achat), et aucun combat résolu par le parser (`fight_id` vide). Les autres
    /// ramassages hors combat (sac ouvert, démantèlement, pacte) ne surviennent pas pendant une
    /// session MARKET — c'est elle qui les écarte, pas leur propre signature.
    last_loot_was_hdv_retrieval: bool,
}

impl SessionState {
    /// Session marchand/HDV ouverte ET active depuis moins de `MARKET_IDLE_MS` — miroir
    /// d'`isMarketOccupationActive`. Une session restée muette trop longtemps (fermeture jamais
    /// écrite) est refermée ici ; un écart négatif (passage de minuit) vaut abandon aussi.
    fn is_market_occupation_active(&mut self, time: &str) -> bool {
        if !self.in_market_occupation {
            return false;
        }
        let idle = time_of_day_ms(time).map(|ms| ms - self.market_activity_at_ms);
        if idle.is_some_and(|idle| (0..=MARKET_IDLE_MS).contains(&idle)) {
            return true;
        }
        self.in_market_occupation = false;
        false
    }

    /// Termine un combat que le log ne terminera jamais — sans résultat (`result: None`, ni gagné
    /// ni perdu, donc aucun événement d'historique) et sans toucher à ses totaux.
    ///
    /// **Incident réel du 2026-09-13** : le client Wakfu fermé (« Sending DisconnectionMessage to
    /// Servers. Reason : {UI Closed} ») en plein combat d'entraînement (Sac à patates), relancé
    /// trois minutes plus tard — la ligne `[FIGHT] End fight` de ce combat n'a jamais été écrite.
    /// Le moteur le gardait `ongoing` pour toujours, `fight_store` le persistait et le restaurait
    /// à chaque redémarrage, et `fight_for_character` le préférait à tous les combats suivants :
    /// panneau Combat affiché en permanence malgré « masqué hors combat », et figé sur ce combat
    /// fantôme pendant que cinq vrais combats se terminaient proprement.
    ///
    /// Deux déclencheurs : le personnage rejoint un AUTRE combat (`abandon_other_fights_of_ally`),
    /// ou le client se déconnecte/redémarre (`suspend_all_ongoing_fights`).
    fn abandon_fight(&mut self, fight_id: i64, time: Option<&str>) {
        let end_ms = time.map(|t| self.date_tracker.full_timestamp_ms(t));
        let Some(fight) = self.fights.get_mut(&fight_id) else {
            return;
        };
        if !fight.snapshot.ongoing {
            return;
        }
        fight.snapshot.ongoing = false;
        fight.snapshot.result = None;
        fight.ended_at_time = time.map(str::to_string);
        fight.ended_at_ms = end_ms;
        self.abandoned_fight_ids.push(fight_id);
    }

    /// Un personnage n'est jamais dans deux combats à la fois : sa jointure au combat
    /// `joined_fight_id` termine tout AUTRE combat encore `ongoing` où il figure comme allié — voir
    /// `abandon_fight`. Sans effet dans le cas nominal (le combat précédent a reçu son `CombatEnd`).
    fn abandon_other_fights_of_ally(&mut self, name: &str, joined_fight_id: i64, time: &str) {
        let key = normalize_wakfu_name(name);
        let stale: Vec<i64> = self
            .fights
            .iter()
            .filter(|(id, fight)| {
                **id != joined_fight_id
                    && fight.snapshot.ongoing
                    && fight
                        .snapshot
                        .fighters
                        .iter()
                        .any(|f| f.is_ally && normalize_wakfu_name(&f.name) == key)
            })
            .map(|(id, _)| *id)
            .collect();
        for fight_id in stale {
            // Nom du personnage en `debug` (constat C6 de `docs/analyse-rgpd.md`) : les deux
            // identifiants de combat suffisent à suivre l'enchaînement dans le journal.
            tracing::info!(
                fight_id,
                joined_fight_id,
                "combat abandonné : le personnage en a rejoint un autre"
            );
            tracing::debug!(
                fight_id,
                character = name,
                "combat abandonné par ce personnage"
            );
            self.abandon_fight(fight_id, Some(time));
        }
    }

    /// Le client s'est déconnecté ou vient de redémarrer (voir `Engine::is_client_cut_line`) : plus
    /// aucun combat n'est en cours côté joueur. Chacun est terminé comme `abandon_fight`, mais
    /// laissé SUSPENDU (`FightWorking::suspended`) : si Wakfu remet le personnage dans ce même
    /// combat à la reconnexion, ses lignes `[_FL_]` rejouées le rouvrent sans dupliquer personne
    /// (voir `apply`, cas `FighterJoined`).
    /// Renvoie les combats effectivement suspendus — l'appelant (`Engine::ingest_batch`) les fait
    /// oublier au parser vendu (`LogParserEngine::close_fight`), qui sinon continuerait de les
    /// désigner comme combat actif pour toute ligne sans nom.
    fn suspend_all_ongoing_fights(&mut self, time: Option<&str>) -> Vec<i64> {
        let ongoing: Vec<i64> = self
            .fights
            .iter()
            .filter(|(_, fight)| fight.snapshot.ongoing)
            .map(|(id, _)| *id)
            .collect();
        for fight_id in &ongoing {
            let fight_id = *fight_id;
            tracing::info!(fight_id, "combat suspendu : client déconnecté ou relancé");
            self.abandon_fight(fight_id, time);
            if let Some(fight) = self.fights.get_mut(&fight_id) {
                fight.suspended = true;
                let mut budget: HashMap<String, usize> = HashMap::new();
                for fighter in &fight.snapshot.fighters {
                    *budget.entry(fighter.name.clone()).or_insert(0) += 1;
                }
                fight.pending_restored_joins = budget;
            }
        }
        ongoing
    }

    /// Renvoie les noms d'ennemis crédités IMPLICITEMENT comme vaincus par le filet de rattrapage
    /// de `CombatEnd` ci-dessous (vide dans tous les autres cas) — l'appelant (`Engine::
    /// ingest_batch`) s'en sert pour créditer la watchlist comme s'il s'agissait d'autant de
    /// `LogEntry::EnemyDefeated` supplémentaires, seul endroit qui connaît `WatchlistState`.
    ///
    /// `sync_events` (L5, §7.1) reçoit tout événement d'historique prêt à synchroniser détecté sur
    /// CETTE ligne : un fight au `CombatEnd`, un purchase à un `Loot` corrélé à une perte de kamas
    /// récente, un trade à un `TradeCompleted`. Motif "out-param" plutôt qu'un second `Vec` en
    /// retour : `apply` a déjà un retour dédié (`implicitly_defeated_enemies`), et l'appelant a de
    /// toute façon besoin d'accumuler ces événements sur PLUSIEURS appels (tout un lot) avant de
    /// les drainer — voir `Engine::pending_sync_events`/`drain_sync_events`.
    fn apply(
        &mut self,
        entry: &LogEntry,
        ctx: ApplyContext<'_>,
        sync_events: &mut Vec<SyncEvent>,
    ) -> Vec<String> {
        let mut implicitly_defeated_enemies = Vec::new();

        // Ferme (flush) une fenêtre d'extraction de pacte déjà expirée AVANT de traiter cette
        // ligne — voir `pact_window_expires_at_ms` : si CETTE ligne est celle qui dépasse
        // l'expiration, elle n'a pas à rejoindre le lot qu'on vient de clore (elle sera réévaluée
        // normalement juste après, comme un nouveau `InteractiveWalkon` rouvrirait la fenêtre le
        // cas échéant). Miroir de `checkPactWindowExpiry`, appelé au même endroit côté web.
        self.check_pact_window_expiry(entry, ctx, sync_events);

        // Détection d'achat marchand/HDV (miroir du préambule d'`apply` côté web,
        // `stats-store.service.ts`) : une perte de kamas immédiatement suivie (fenêtre
        // `PURCHASE_WINDOW_MS`) d'un ramassage en fait un achat, jamais du butin de combat — voir
        // la doc de `FightWorking::loot`. `pending_purchase` est remis à `None` après TOUTE ligne
        // qui n'est pas elle-même une nouvelle perte de kamas (même règle que le web : un achat
        // groupé où plusieurs objets suivent une seule perte n'associe l'achat qu'au tout premier
        // ramassage, les suivants restent traités comme avant — écart de fidélité assumé, voir la
        // doc de module de `history.rs`).
        let mut purchase_loot = false;
        self.last_loot_was_hdv_retrieval = false;
        if let LogEntry::Loot {
            item,
            quantity,
            time,
            fight_id,
        } = entry
        {
            if let Some((amount, pending_time_ms)) = self.pending_purchase {
                if let Some(time_ms) = time_of_day_ms(time) {
                    if time_ms - pending_time_ms <= PURCHASE_WINDOW_MS {
                        purchase_loot = true;
                        sync_events.push(build_purchase_sync_event(
                            item,
                            *quantity,
                            amount,
                            time,
                            self.date_tracker.full_timestamp_ms(time),
                            ctx,
                        ));
                    }
                }
            }
            // Retrait HDV (voir `last_loot_was_hdv_retrieval`) : session MARKET active, pas
            // d'achat, pas de combat. Tout ramassage pendant la session la garde en vie, comme
            // côté web — un achat aussi.
            if self.is_market_occupation_active(time) {
                self.last_loot_was_hdv_retrieval = !purchase_loot && fight_id.is_none();
                if let Some(time_ms) = time_of_day_ms(time) {
                    self.market_activity_at_ms = time_ms;
                }
            }
            // Un ramassage survenant pendant une fenêtre d'extraction de pacte ouverte (voir
            // `pact_window_expires_at_ms`) n'est jamais du butin de combat, même si un combat est
            // actif au même moment (`fight_id` résolu par le parser pour un personnage en combat
            // sur un autre compte, ou combat encore ouvert en mémoire) — même règle que pour un
            // achat, qui reste prioritaire. Miroir d'`isPacteLoot` (`stats-store.service.ts`).
            let pact_loot = !purchase_loot && self.pact_window_expires_at_ms.is_some();
            if pact_loot {
                self.add_to_pact_batch(item, *quantity, time);
            }
            // Cycle de démantèlement d'objet (« Vous avez perdu X » puis « Vous avez ramassé
            // des ressources ») : le ramassage qui suit immédiatement une perte d'objet n'est pas
            // du butin de combat non plus — miroir d'`isDismantleLoot`, mêmes priorités (achat,
            // puis pacte, puis démantèlement).
            let dismantle_loot = !purchase_loot
                && !pact_loot
                && match (self.pending_item_loss, time_of_day_ms(time)) {
                    (Some(loss_time_ms), Some(time_ms)) => {
                        time_ms - loss_time_ms <= PURCHASE_WINDOW_MS
                    }
                    _ => false,
                };
            if !purchase_loot && !pact_loot && !dismantle_loot {
                if let Some(fight_id) = fight_id {
                    if let Some(fight) = self.fights.get_mut(fight_id) {
                        // Fusionne avec une ligne déjà accumulée pour ce même objet plutôt que
                        // d'empiler une entrée par ramassage : un même objet peut être lâché par
                        // plusieurs monstres (ou en plusieurs lignes `[_LO_]`) au sein d'un même
                        // combat, et `FightPayload::loot` doit refléter UN total par objet — comme
                        // le fait déjà le client web en agrégeant côté lecture directe du log. Sans
                        // cette fusion, `build_fight_sync_event` (plus bas) sérialisait autant de
                        // lignes que de ramassages bruts (ex. "Eclats x48" répété 3 fois au lieu
                        // d'un unique "Eclats x144"), désaccord visible entre les combats alimentés
                        // par l'overlay et ceux lus directement depuis `wakfu.log` par le web.
                        match fight.loot.iter_mut().find(|(name, _)| name == item) {
                            Some((_, existing_quantity)) => *existing_quantity += *quantity,
                            None => fight.loot.push((item.clone(), *quantity)),
                        }
                    }
                }
            }
        }
        if !matches!(entry, LogEntry::KamaLoss { .. }) {
            self.pending_purchase = None;
        }
        if !matches!(entry, LogEntry::ItemLoss { .. }) {
            self.pending_item_loss = None;
        }

        // Un gain de kamas hors combat en attente de confirmation (voir `pending_hdv_kama_gain`)
        // est committé comme récupération de kamas HDV dès que CETTE ligne n'est pas l'échange qui
        // l'expliquerait — avant de traiter la ligne courante elle-même. Miroir exact de
        // `resolvePendingHdvKamaGain`, appelé au même endroit côté web (après le préambule achat,
        // avant le `switch` principal).
        if let Some((amount, pending_time, pending_time_ms)) = self.pending_hdv_kama_gain.take() {
            let explained_by_this_trade = matches!(entry, LogEntry::TradeCompleted { time, .. }
                if time_of_day_ms(time).is_some_and(|ms| (ms - pending_time_ms).abs() <= PURCHASE_WINDOW_MS));
            if !explained_by_this_trade {
                let occurred_at_ms = self.date_tracker.full_timestamp_ms(&pending_time);
                sync_events.push(build_purchase_sync_event(
                    HDV_KAMAS_SALE_ITEM,
                    0,
                    amount,
                    &pending_time,
                    occurred_at_ms,
                    ctx,
                ));
            }
        }

        match entry {
            LogEntry::LogDateAnchor {
                year, month, day, ..
            } => {
                self.date_tracker.set_anchor(*year, *month, *day);
            }
            LogEntry::FighterJoined {
                fight_id,
                name,
                breed,
                fighter_id,
                is_controlled_by_ai,
                summoned_by,
                ..
            } => {
                let started_at_ms = self.date_tracker.full_timestamp_ms(entry.time());
                self.ensure_fight(*fight_id, started_at_ms);
                if summoned_by.is_some() {
                    // Voir `FightWorking::summon_names` : jamais de ligne pour une invocation,
                    // quel que soit `is_controlled_by_ai` (toujours `true` en pratique côté log,
                    // même pour une invocation alliée) — retour anticipé, comme
                    // `registerFighterJoin` côté web.
                    if let Some(fight) = self.fights.get_mut(fight_id) {
                        fight.summon_names.insert(name.to_lowercase());
                    }
                    return implicitly_defeated_enemies;
                }
                // Un joueur n'est que dans un seul combat à la fois (voir
                // `abandon_other_fights_of_ally`, 2026-09-13) — les invocations sont déjà sorties
                // juste au-dessus, un ennemi (IA) n'est jamais concerné.
                if !*is_controlled_by_ai {
                    self.abandon_other_fights_of_ally(name, *fight_id, entry.time());
                }
                // Combat SUSPENDU par une coupure du client (voir `suspend_all_ongoing_fights`) que
                // le personnage retrouve à la reconnexion : rouvert tel quel, totaux compris. Les
                // jointures rejouées consomment alors le budget ci-dessous, hors rattrapage.
                let rejoining_suspended = self
                    .fights
                    .get_mut(fight_id)
                    .filter(|fight| fight.suspended)
                    .map(|fight| {
                        if !fight.snapshot.ongoing {
                            tracing::info!(
                                fight_id,
                                "combat suspendu rouvert : le personnage y revient"
                            );
                        }
                        fight.snapshot.ongoing = true;
                        fight.snapshot.result = None;
                        fight.ended_at_time = None;
                        fight.ended_at_ms = None;
                    })
                    .is_some();
                // Combat restauré (`fight_store`, §9 du plan) en plein rattrapage : cette ligne
                // `[_FL_]` est-elle l'une de celles qui avaient déjà produit un combattant restauré
                // (voir la doc de `pending_restored_joins`) ? Si oui, consomme le jeton et s'arrête
                // là — `upsert_fighter` dupliquerait sinon ce combattant déjà affiché. Hors
                // rattrapage (lignes lues en direct), le budget n'est délibérément jamais consulté —
                // sauf pour un combat suspendu (voir ci-dessus) : une jointure de ce nom APRÈS le
                // rattrapage est sinon toujours une vraie nouvelle instance (le combat continue en
                // direct), jamais un doublon à absorber.
                if ctx.in_initial_sweep || rejoining_suspended {
                    if let Some(fight) = self.fights.get_mut(fight_id) {
                        if let Some(remaining) = fight.pending_restored_joins.get_mut(name) {
                            if *remaining > 0 {
                                *remaining -= 1;
                                fight.fighter_ids_seen.insert(*fighter_id);
                                return implicitly_defeated_enemies;
                            }
                        }
                    }
                }
                // Réémission d'une jointure déjà vue (voir `FightWorking::fighter_ids_seen`) :
                // ce combattant a déjà sa ligne, rien à créer.
                if let Some(fight) = self.fights.get_mut(fight_id) {
                    if !fight.fighter_ids_seen.insert(*fighter_id) {
                        return implicitly_defeated_enemies;
                    }
                }
                let is_ally = !is_controlled_by_ai;
                let (class_name, gender) = if is_ally {
                    resolve_ally_class(name, *breed, ctx.roster)
                } else {
                    (None, Gender::M) // un ennemi n'a jamais de classe (breed pas déterministe ici)
                };
                self.upsert_fighter(*fight_id, name, is_ally, class_name, gender, Some(*breed));
            }
            // Établit QUI agit maintenant sous ce nom (voir `FightWorking::register_fight_turn`) —
            // c'est CE siège qui recevra les lignes de dégâts/soin de cet attaquant jusqu'au
            // prochain sort lancé par ce même nom. Miroir de `registerFightTurn`, cas
            // `'spell-cast'` de `StatsStoreService.apply()`.
            LogEntry::SpellCast {
                caster,
                spell,
                critical,
                fight_id: Some(fight_id),
                ..
            } => {
                if let Some(fight) = self.fights.get_mut(fight_id) {
                    // Bloc « ligne de sorts » (voir `FighterDamage::last_turn_casts`) : pour
                    // tout combattant connu, remise à zéro au premier sort d'un nouveau tour de
                    // CE lanceur, puis ajout dans l'ordre du log, borné ; chaque camp suit son
                    // propre dernier lanceur (`last_ally_caster`/`last_enemy_caster`).
                    if let Some((idx, starts_turn)) = fight.register_fight_turn(caster) {
                        let turn = fight.turn_count;
                        if let Some(fighter) = fight.snapshot.fighters.get_mut(idx) {
                            if starts_turn {
                                fighter.last_turn_casts.clear();
                                fighter.last_turn = turn;
                            }
                            if fighter.last_turn_casts.len() < MAX_LAST_TURN_CASTS {
                                fighter.last_turn_casts.push(SpellCastRecord {
                                    spell: spell.clone(),
                                    critical: *critical,
                                });
                            }
                            if fighter.is_ally {
                                fight.snapshot.last_ally_caster = Some(idx);
                            } else {
                                fight.snapshot.last_enemy_caster = Some(idx);
                            }
                        }
                    }
                }
            }
            LogEntry::TurnEnded {
                fight_id: Some(fight_id),
                ..
            } => {
                if let Some(fight) = self.fights.get_mut(fight_id) {
                    fight.end_own_turn();
                }
            }
            LogEntry::Damage {
                fight_id: Some(fight_id),
                attacker,
                amount,
                spell,
                element,
                time,
                ..
            } => {
                let turn = self.fights.get(fight_id).map_or(1, |f| f.turn_count);
                if let Some(fighter) = self.fighter_mut(*fight_id, attacker, time) {
                    fighter.total_damage += amount;
                    TurnSpells::add(
                        &mut fighter.turn_spells.damage,
                        spell,
                        turn,
                        damage_element_label(*element),
                        *amount,
                    );
                    // Ventilation par sort/élément (L5, §7.1) — miroir de `SpellBreakdownRow`, mais
                    // UNIQUEMENT pour les dégâts (voir la doc de `FighterDamage::spells` et de
                    // `build_fight_sync_event` pour le raisonnement de ce choix, les soins n'y
                    // entrent volontairement pas).
                    *fighter
                        .spells
                        .entry(spell.clone())
                        .or_default()
                        .entry(damage_element_label(*element).to_string())
                        .or_insert(0) += amount;
                }
            }
            LogEntry::Heal {
                fight_id: Some(fight_id),
                attacker,
                amount,
                spell,
                element,
                time,
                ..
            } => {
                let turn = self.fights.get(fight_id).map_or(1, |f| f.turn_count);
                if let Some(fighter) = self.fighter_mut(*fight_id, attacker, time) {
                    fighter.total_heal += amount;
                    TurnSpells::add(
                        &mut fighter.turn_spells.heal,
                        spell,
                        turn,
                        damage_element_label(*element),
                        *amount,
                    );
                    // Ventilation par sort/élément — voir `FighterDamage::heal_spells`. Même
                    // chemin que les dégâts ci-dessus, mais dans sa PROPRE ventilation : un soin
                    // n'a jamais été, et ne doit jamais devenir, un dégât de plus dans `spells`
                    // (`build_fight_sync_event` alimente `FightParticipantPayload::damage`
                    // depuis celle-ci).
                    *fighter
                        .heal_spells
                        .entry(spell.clone())
                        .or_default()
                        .entry(damage_element_label(*element).to_string())
                        .or_insert(0) += amount;
                }
            }
            // Armure DONNÉE (jamais une perte : le parser vendu filtre le signe `-`, voir
            // `ARMOR_RE` dans `engine-js/src/log-parser.ts`), pour les DEUX camps — même chemin
            // d'attribution que les dégâts et les soins (`fighter_mut` résout le siège exact d'un
            // nom porté par plusieurs combattants, et refuse une invocation, dont l'action a déjà
            // été réattribuée à son invocateur par le parser).
            LogEntry::Armor {
                fight_id: Some(fight_id),
                attacker,
                amount,
                spell,
                time,
                ..
            } => {
                let turn = self.fights.get(fight_id).map_or(1, |f| f.turn_count);
                if let Some(fighter) = self.fighter_mut(*fight_id, attacker, time) {
                    fighter.total_armor += amount;
                    TurnSpells::add(
                        &mut fighter.turn_spells.armor,
                        spell,
                        turn,
                        damage_element_label(DamageElement::Inconnu),
                        *amount,
                    );
                    // `DamageElement::Inconnu` en dur, jamais un élément deviné : une ligne
                    // d'armure ne porte pas de tag élémentaire (voir `FighterDamage::armor_spells`).
                    *fighter
                        .armor_spells
                        .entry(spell.clone())
                        .or_default()
                        .entry(damage_element_label(DamageElement::Inconnu).to_string())
                        .or_insert(0) += amount;
                }
            }
            LogEntry::EnemyDefeated {
                name,
                fight_id: Some(fight_id),
                ..
            } => {
                self.mark_resolved(*fight_id, name);
                // `EnemyDefeated` couvre aussi bien un ennemi qu'un allié (voir la doc de
                // `FighterDamage::is_ko`) : poser le drapeau d'affichage sur CE combattant précis,
                // indépendamment de `resolved_enemies` (partagé avec `EnemyFled`, où ce drapeau ne
                // doit PAS être posé — voir plus bas).
                self.mark_ko(*fight_id, name);
            }
            // Un combattant qui s'échappe n'a PAS été vaincu, même si le combat se termine par une
            // victoire (mimique qui se révèle puis fuit) — marqué "résolu" quand même pour que le
            // filet de rattrapage de `CombatEnd` ci-dessous ne le crédite pas à tort. Miroir de
            // `registerFightFlee` (`stats-store.service.ts`), qui n'appelle jamais `registerDefeat`.
            LogEntry::EnemyFled {
                name,
                fight_id: Some(fight_id),
                ..
            } => {
                self.mark_resolved(*fight_id, name);
                if let Some(fight) = self.fights.get_mut(fight_id) {
                    fight.fled_names.insert(name.to_lowercase());
                }
            }
            LogEntry::CombatEnd {
                fight_id, result, ..
            } => {
                let end_ms = self.date_tracker.full_timestamp_ms(entry.time());
                let won = *result == FightResult::Won;
                if let Some(fight) = self.fights.get_mut(fight_id) {
                    fight.snapshot.ongoing = false;
                    fight.snapshot.result = Some(*result);
                    // Voir `FightWorking::ended_at_time`/`ended_at_ms` : nécessaires pour rebâtir
                    // ce combat plus tard s'il devient sibling d'un run découvert par un combat
                    // plus récent (voir `resolve_dungeon_assignment`).
                    fight.ended_at_time = Some(entry.time().to_string());
                    fight.ended_at_ms = Some(end_ms);
                    // Filet de rattrapage — miroir de `finalizeFight` (`stats-store.service.ts`) :
                    // le dernier ennemi d'un combat (souvent le boss) meurt parfois EXACTEMENT en
                    // même temps que le combat se termine, sans jamais produire sa propre ligne
                    // "est KO !"/"est hors-combat !" (constaté en session, 2026-09-01 : boss "El
                    // Pochito" jamais crédité dans le Suivi malgré une victoire confirmée par le
                    // butin ramassé juste après — vérifié dans le vrai wakfu.log, aucune ligne de
                    // défaite ne précède le ramassage). Un combat GAGNÉ implique que tout ennemi
                    // ayant rejoint et jamais résolu (ni vaincu explicitement, ni en fuite) est
                    // mort en même temps que le combat.
                    if won {
                        for fighter in &fight.snapshot.fighters {
                            if fighter.is_ally {
                                continue;
                            }
                            if fight.resolved_enemies.insert(fighter.name.to_lowercase()) {
                                implicitly_defeated_enemies.push(fighter.name.clone());
                            }
                        }
                    }
                }
                match result {
                    FightResult::Won => self.totals.fights_won += 1,
                    FightResult::Lost => self.totals.fights_lost += 1,
                }
                // L5, §7.1 : un combat terminé est toujours prêt à synchroniser, qu'il soit gagné
                // ou perdu — construit AVANT `prune_ended_fights()` ci-dessous, qui retire ce
                // combat de `self.fights` dès que la limite `MAX_TRACKED_FIGHTS` l'exige.
                if self.fights.contains_key(fight_id) {
                    // Voir `resolve_dungeon_assignment` : ce combat rejoint-il un run multi-salles
                    // (donjon `TWO_ROOMS`/`THREE_ROOMS`/`FOUR_ROOMS`) déjà entamé ? `fight_id` est
                    // TOUJOURS le représentant d'un run trouvé ici (c'est nécessairement le combat
                    // le plus récent de la session — voir la doc de tête de `dungeon_run.rs`).
                    let (dungeon, siblings) = self.resolve_dungeon_assignment(*fight_id, ctx);
                    let dungeon_id = dungeon.as_ref().map(|(id, _)| *id);

                    // Siblings du run (salles/tentatives antérieures déjà envoyées SANS
                    // rattachement) : renvoyés à leur tour avec le MÊME dungeonId et la MÊME
                    // graine de run (la signature de CE combat, calculée une seule fois) — miroir
                    // de `HistorySyncService.recordFight`, boucle sur `assignment.siblings`.
                    if let (Some(dungeon_id), false) = (dungeon_id, siblings.is_empty()) {
                        let run_signature = self
                            .fights
                            .get(fight_id)
                            .map(|fight| fight_own_signature(fight, entry.time(), won));
                        for sibling_id in &siblings {
                            let Some(sibling) = self.fights.get(sibling_id) else {
                                continue;
                            };
                            let (Some(sib_time), Some(sib_end_ms)) =
                                (sibling.ended_at_time.clone(), sibling.ended_at_ms)
                            else {
                                continue; // ne devrait pas arriver : un sibling est par définition déjà terminé
                            };
                            let sib_won = matches!(sibling.snapshot.result, Some(FightResult::Won));
                            sync_events.push(build_fight_sync_event(
                                sibling,
                                &sib_time,
                                sib_won,
                                sib_end_ms,
                                ctx,
                                Some((dungeon_id, run_signature.clone())),
                            ));
                        }
                    }

                    if let Some(fight) = self.fights.get(fight_id) {
                        sync_events.push(build_fight_sync_event(
                            fight,
                            entry.time(),
                            won,
                            end_ms,
                            ctx,
                            dungeon,
                        ));
                    }
                }
                self.prune_ended_fights();
            }
            LogEntry::KamaGain {
                amount,
                fight_id,
                time,
            } => {
                self.totals.kamas_gained += amount;
                match fight_id {
                    Some(fight_id) => {
                        if let Some(fight) = self.fights.get_mut(fight_id) {
                            fight.kamas_gained += amount;
                        }
                    }
                    // Gain hors combat : candidat à une récupération de kamas HDV, sauf s'il vient
                    // d'être expliqué par un échange tout juste conclu — voir
                    // `consider_hdv_kama_gain` et la doc de `pending_hdv_kama_gain`.
                    None => self.consider_hdv_kama_gain(*amount, time),
                }
            }
            LogEntry::KamaLoss { amount, time } => {
                self.totals.kamas_lost += amount;
                self.pending_purchase = time_of_day_ms(time).map(|ms| (*amount, ms));
                if let (true, Some((_, ms))) = (self.in_market_occupation, self.pending_purchase) {
                    self.market_activity_at_ms = ms;
                }
            }
            LogEntry::XpGain {
                character,
                amount,
                fight_id,
                ..
            } => {
                self.totals.xp_gained += amount;
                if let Some(fight_id) = fight_id {
                    if let Some(fight) = self.fights.get_mut(fight_id) {
                        // Miroir exact de `registerFightXp` : ni la ventilation par participant NI
                        // le total du combat (`FightPayload::xp_gained` = `record.xp.reduce(sum)`,
                        // qui ne lit QUE les entrées poussées par `registerFightXp`) ne créditent un
                        // nom qui n'a jamais rejoint CE combat précis (`isRosterMember`, ici "membre
                        // de CE combat", pas du roster de compte) — un fightId mal résolu (repli sur
                        // le dernier combat courant côté web) ne doit jamais gonfler le total d'un
                        // AUTRE combat. `fighter_index` ne pointe que vers des combattants ayant
                        // réellement rejoint ce combat, et seul le PREMIER (`ids.first()`) d'un nom
                        // partagé est crédité (plusieurs instances homonymes ne multiplient jamais
                        // l'XP par leur nombre).
                        if let Some(&idx) = fight
                            .fighter_index
                            .get(character)
                            .and_then(|ids| ids.first())
                        {
                            fight.xp_gained_total += amount;
                            fight.snapshot.fighters[idx].xp_gained += amount;
                        }
                    }
                }
            }
            LogEntry::ChallengeResult {
                success, fight_id, ..
            } => {
                // Le total de SESSION d'abord, et sans condition sur `fight_id` : voir
                // `SessionTotals::challenges_passed`. Un challenge dont le combat n'a pas été
                // résolu par le parser reste un challenge tenté.
                if *success {
                    self.totals.challenges_passed += 1;
                } else {
                    self.totals.challenges_failed += 1;
                }
                if let Some(fight) = (*fight_id).and_then(|id| self.fights.get_mut(&id)) {
                    if *success {
                        fight.challenges_passed += 1;
                    } else {
                        fight.challenges_failed += 1;
                    }
                }
            }
            LogEntry::Loot {
                item,
                quantity,
                time,
                ..
            } => {
                // `loot_count`/`recent_loot` comptent TOUT ramassage, qu'il vienne d'un combat,
                // d'un achat marchand/HDV ou d'une extraction de pacte : ce sont les objets
                // ramassés de la session, pas le butin d'un combat (seul ce dernier, `FightWorking
                // ::loot`, exclut les trois cas — voir le préambule d'`apply`). Écart assumé avec
                // le web, qui range les objets de pacte dans un `sessionPactItems` distinct de
                // `sessionLoot` parce que sa carte Récap leur consacre une section : la bande de
                // récap de l'overlay n'affiche qu'un compteur d'objets, où les séparer ferait
                // simplement disparaître ces objets de l'affichage.
                self.totals.loot_count += quantity;
                self.recent_loot.push(LootItem {
                    time: time.clone(),
                    item: item.clone(),
                    quantity: *quantity,
                });
                if self.recent_loot.len() > RECENT_LOOT_CAPACITY {
                    self.recent_loot.remove(0);
                }
            }
            LogEntry::InteractiveWalkon { time } => {
                self.open_or_extend_pact_window(time);
            }
            LogEntry::ItemLoss { time, .. } => {
                self.pending_item_loss = time_of_day_ms(time);
            }
            LogEntry::TradeCompleted { time, sides } => {
                // Voir `pending_hdv_kama_gain` : un gain de kamas hors combat qui vient tout juste
                // d'être expliqué par CET échange est déjà traité ci-dessus (résolution en tête de
                // fonction) — cet horodatage sert au cas symétrique (le gain survient APRÈS
                // l'échange qui l'explique), consulté par `consider_hdv_kama_gain`.
                self.last_trade_completed_at_ms = time_of_day_ms(time);
                let occurred_ms = self.date_tracker.full_timestamp_ms(time);
                if let Some(event) = build_trade_sync_event(time, sides, occurred_ms, ctx) {
                    sync_events.push(event);
                }
            }
            // `market-occupation` : suivi depuis le 2026-10-05 pour reconnaître un retrait HDV
            // (voir `last_loot_was_hdv_retrieval`), et pour ça seulement — le butin de combat
            // l'ignore toujours, contrairement au web (`isPurchaseLoot = priceKnown ||
            // inMarketOccupation`) : sur `tests/wakfu.log` (2026-08-04), l'ouverture de 20:33:04
            // n'est jamais refermée, et c'est `MARKET_IDLE_MS` seul qui l'éteint. Un retrait exige
            // en plus un `fight_id` vide, ce qu'aucun butin de combat n'a.
            LogEntry::MarketOccupation { time, active } => {
                self.in_market_occupation = *active;
                if let Some(time_ms) = time_of_day_ms(time) {
                    self.market_activity_at_ms = time_ms;
                }
            }
            // `client-lifecycle` : la coupure du client est traitée EN AMONT du parseur, par
            // `Engine::ingest_batch` (voir `is_client_cut_line`, qui reconnaît aussi la perte de
            // connexion et la bannière de démarrage). Reste la session MARKET, que le client
            // arrêté ne refermera jamais.
            LogEntry::ClientLifecycle { .. } => {
                self.in_market_occupation = false;
            }
            // Hors périmètre de ce premier slice (voir le commentaire de module) : chat,
            // combat-defeat-marker, combat-start (ne porte pas de fightId, voir le TS vendu),
            // et les variantes sans fightId (kamas/loot hors combat, dégâts non résolus,
            // spell-cast/enemy-defeated/fled/challenge-result sans fightId résolu par le parser).
            _ => {}
        }
        implicitly_defeated_enemies
    }

    /// Met en attente un gain de kamas hors combat comme candidat à une récupération de kamas HDV
    /// (voir `HDV_KAMAS_SALE_ITEM`) — miroir exact de `considerHdvKamaGain` (`stats-store.service.
    /// ts`). Annulé si un `TradeCompleted` vient d'être traité dans la fenêtre `PURCHASE_WINDOW_MS`
    /// (cas où l'échange PRÉCÈDE la ligne de gain — le cas symétrique, où l'échange SUIT, est
    /// géré par `apply`, résolution en tête de fonction).
    fn consider_hdv_kama_gain(&mut self, amount: i64, time: &str) {
        let Some(time_ms) = time_of_day_ms(time) else {
            return;
        };
        if let Some(last_trade_ms) = self.last_trade_completed_at_ms {
            if (time_ms - last_trade_ms).abs() <= PURCHASE_WINDOW_MS {
                return; // déjà expliqué par l'échange qui vient d'être traité
            }
        }
        self.pending_hdv_kama_gain = Some((amount, time.to_string(), time_ms));
    }

    /// Committe SANS CONDITION le gain en attente (voir `pending_hdv_kama_gain`) — à appeler par
    /// `Engine::ingest_batch` en fin de lot, pour ne jamais le perdre si la prochaine ligne tarde
    /// à arriver (voire une reconnexion qui viderait silencieusement l'état). Miroir exact de
    /// `flushPendingHdvKamaGain`, appelé au même moment côté web (fin d'`ingest()`).
    /// Ferme (flush) la fenêtre d'extraction de pacte courante si `entry` arrive après son
    /// expiration — miroir de `checkPactWindowExpiry`, appelée en tête d'`apply`. Une ligne sans
    /// heure exploitable (jamais observée en pratique, `time_of_day_ms` ne renvoie `None` que sur
    /// un horodatage malformé) laisse la fenêtre telle quelle plutôt que de clore un lot sur une
    /// base non datable.
    fn check_pact_window_expiry(
        &mut self,
        entry: &LogEntry,
        ctx: ApplyContext<'_>,
        sync_events: &mut Vec<SyncEvent>,
    ) {
        // Chaque ligne nourrit l'horloge, fenêtre ouverte ou non : c'est ainsi qu'elle voit passer
        // minuit.
        let now = self.pact_clock.monotonic_ms(entry.time());
        let Some(expires_at) = self.pact_window_expires_at_ms else {
            return;
        };
        if now.is_some_and(|ms| ms > expires_at) {
            self.flush_pending_pact_batch(ctx, sync_events);
        }
    }

    /// Ouvre une nouvelle fenêtre d'extraction de pacte, ou prolonge celle déjà en cours — appelée
    /// par `InteractiveWalkon` ET par chaque ramassage qui rejoint le lot courant
    /// (`add_to_pact_batch`), pour ne pas couper un lot qui s'étale sur plus que la fenêtre.
    /// Miroir d'`openOrExtendPactWindow`.
    fn open_or_extend_pact_window(&mut self, time: &str) {
        // La ligne courante a déjà nourri l'horloge (`check_pact_window_expiry`, en tête
        // d'`apply`) : la relire ne compte aucun jour de plus.
        if let Some(time_ms) = self.pact_clock.monotonic_ms(time) {
            self.pact_window_expires_at_ms = Some(time_ms + PACT_EXTRACTION_WINDOW_MS);
        }
    }

    /// Ajoute un objet au lot d'extraction de pacte en cours (créé si besoin) — miroir
    /// d'`addToPactBatch`. Fusionne par nom normalisé en minuscules, comme le web.
    fn add_to_pact_batch(&mut self, item: &str, quantity: i64, time: &str) {
        let batch = self.pending_pact_batch.get_or_insert_with(|| PactBatch {
            items: Vec::new(),
            first_time: time.to_string(),
        });
        let key = item.to_lowercase();
        match batch
            .items
            .iter_mut()
            .find(|(existing, _, _)| *existing == key)
        {
            Some((_, _, existing_quantity)) => *existing_quantity += quantity,
            None => batch.items.push((key, item.to_string(), quantity)),
        }
        self.open_or_extend_pact_window(time);
    }

    /// Committe le lot d'extraction de pacte en cours en un `SyncEvent` `Pact` — miroir de
    /// `flushPendingPactBatch`/`registerPactExtraction`. Jamais appelée en fin de lot de lignes
    /// (voir la doc de `pending_pact_batch`).
    fn flush_pending_pact_batch(
        &mut self,
        ctx: ApplyContext<'_>,
        sync_events: &mut Vec<SyncEvent>,
    ) {
        self.pact_window_expires_at_ms = None;
        let Some(batch) = self.pending_pact_batch.take() else {
            return;
        };
        if batch.items.is_empty() {
            return;
        }
        let occurred_at_ms = self.date_tracker.full_timestamp_ms(&batch.first_time);
        tracing::debug!(
            items = batch.items.len(),
            time = %batch.first_time,
            "extraction de pacte clôturée"
        );
        sync_events.push(build_pact_sync_event(&batch, occurred_at_ms, ctx));
    }

    fn flush_pending_hdv_kama_gain(
        &mut self,
        ctx: ApplyContext<'_>,
        sync_events: &mut Vec<SyncEvent>,
    ) {
        let Some((amount, time, _)) = self.pending_hdv_kama_gain.take() else {
            return;
        };
        let occurred_at_ms = self.date_tracker.full_timestamp_ms(&time);
        sync_events.push(build_purchase_sync_event(
            HDV_KAMAS_SALE_ITEM,
            0,
            amount,
            &time,
            occurred_at_ms,
            ctx,
        ));
    }

    /// Résout l'assignation de donjon d'un combat qui vient de se terminer — miroir de
    /// `HistorySyncService.resolveDungeonAssignment` (voir la doc de tête de `dungeon_run.rs`) :
    /// 1. Regroupe TOUS les combats connus de la session (`self.fights`, non `ongoing`, plus
    ///    récent en premier — voir `group_dungeon_runs`) et cherche si `fight_id` appartient à un
    ///    run multi-salles tout juste complété.
    /// 2. Si oui : renvoie `(Some((dungeonId, None)), siblings)` — `None` en 2ᵉ position signale à
    ///    `build_fight_sync_event` d'utiliser la signature de CE combat comme graine du run (il en
    ///    est le représentant, voir la doc de tête du module) ; `siblings` liste les AUTRES combats
    ///    du run (salles/tentatives déjà envoyées sans rattachement), à renvoyer à leur tour.
    /// 3. Sinon : repli sur la résolution PROPRE à ce seul combat (`find_dungeon_for_enemies`,
    ///    couvre aussi les donjons à un seul combat — brèche, arcade... — qui ne passent jamais
    ///    par le regroupement multi-salles) — `siblings` toujours vide dans ce cas.
    ///
    /// `None` sans même essayer si le catalogue ou le référentiel de donjons ne sont pas encore
    /// chargés (`ctx.catalog`/`ctx.dungeons`) — jamais une erreur, voir la doc de `ApplyContext`.
    fn resolve_dungeon_assignment(
        &self,
        fight_id: i64,
        ctx: ApplyContext<'_>,
    ) -> (Option<(i64, Option<String>)>, Vec<i64>) {
        let (Some(catalog), Some(dungeons)) = (ctx.catalog, ctx.dungeons) else {
            return (None, Vec::new());
        };

        let mut records: Vec<GroupableFight> = self
            .fights
            .values()
            .filter(|f| !f.snapshot.ongoing)
            .map(|f| GroupableFight {
                id: f.snapshot.fight_id,
                won: matches!(f.snapshot.result, Some(FightResult::Won)),
            })
            .collect();
        // Plus récent en premier — même convention que `HistoryArchiveService.mergedFights`
        // côté web, requise par `group_dungeon_runs` (voir sa doc).
        records.sort_by_key(|r| std::cmp::Reverse(r.id));

        let find_dungeon = |id: i64| -> Option<&DungeonEntry> {
            let fight = self.fights.get(&id)?;
            find_dungeon_for_enemies(catalog, dungeons, &fight_enemy_names(fight))
        };
        let has_archi_enemy = |id: i64| -> bool {
            self.fights.get(&id).is_some_and(|fight| {
                fight_enemy_names(fight)
                    .iter()
                    .any(|name| catalog.find_monster_is_archi(name, None))
            })
        };
        let room_composition_key = |id: i64| -> String {
            self.fights
                .get(&id)
                .map(|fight| enemy_composition_key(&fight_enemy_names(fight)))
                .unwrap_or_default()
        };

        let entries = group_dungeon_runs(
            &records,
            find_dungeon,
            has_archi_enemy,
            room_composition_key,
        );

        let run = entries.iter().find_map(|found| match found {
            DungeonHistoryEntry::DungeonRun { dungeon, fight_ids }
                if fight_ids.contains(&fight_id) =>
            {
                Some((*dungeon, fight_ids.clone()))
            }
            _ => None,
        });

        match run {
            Some((dungeon, fight_ids)) => {
                let siblings = fight_ids.into_iter().filter(|id| *id != fight_id).collect();
                (Some((dungeon.id, None)), siblings)
            }
            None => {
                let own = self
                    .fights
                    .get(&fight_id)
                    .and_then(|fight| {
                        find_dungeon_for_enemies(catalog, dungeons, &fight_enemy_names(fight))
                    })
                    .map(|dungeon| (dungeon.id, None));
                (own, Vec::new())
            }
        }
    }

    /// Marque un nom d'ennemi comme "résolu" pour ce combat (vaincu explicitement ou en fuite) —
    /// voir `resolved_enemies` et le filet de rattrapage de `CombatEnd` ci-dessus. No-op si le
    /// combat n'est pas suivi (jamais vu de `FighterJoined`, ex. combat déjà en cours à l'ouverture
    /// du fichier — même défense que `registerFightDefeat`/`registerFightFlee` côté web).
    fn mark_resolved(&mut self, fight_id: i64, name: &str) {
        if let Some(fight) = self.fights.get_mut(&fight_id) {
            fight.resolved_enemies.insert(name.to_lowercase());
        }
    }

    /// Pose `FighterDamage::is_ko = true` sur CHAQUE ligne de `fight.snapshot.fighters` dont le nom
    /// correspond (comparaison insensible à la casse, même règle que `resolved_enemies`/
    /// `fled_names`) — toutes les instances d'un nom ambigu (homonymes, limite déjà assumée
    /// ailleurs dans ce module, voir `EntityClassifierService` côté web) plutôt qu'une seule au
    /// hasard. No-op si le combat n'est pas suivi ou si `name` ne correspond à aucun combattant
    /// déjà rejoint (ex. `FighterJoined` manqué, combat déjà en cours à l'ouverture du fichier) —
    /// même défense que `mark_resolved`.
    fn mark_ko(&mut self, fight_id: i64, name: &str) {
        let Some(fight) = self.fights.get_mut(&fight_id) else {
            return;
        };
        let lower = name.to_lowercase();
        for fighter in &mut fight.snapshot.fighters {
            if fighter.name.to_lowercase() == lower {
                fighter.is_ko = true;
            }
        }
    }

    fn ensure_fight(&mut self, fight_id: i64, started_at_ms: i64) {
        self.fights.entry(fight_id).or_insert_with(|| FightWorking {
            snapshot: FightSnapshot {
                fight_id,
                ongoing: true,
                result: None,
                fighters: Vec::new(),
                started_at_ms,
                last_ally_caster: None,
                last_enemy_caster: None,
            },
            fighter_index: HashMap::new(),
            fighter_ids_seen: std::collections::HashSet::new(),
            resolved_enemies: std::collections::HashSet::new(),
            initiative_seats: Vec::new(),
            initiative_cursor: 0,
            last_turn_actor: None,
            last_resolved_seat_by_name: HashMap::new(),
            turn_count: 1,
            turn_seats_seen: std::collections::HashSet::new(),
            summon_names: std::collections::HashSet::new(),
            fled_names: std::collections::HashSet::new(),
            // Combat découvert normalement (pas restauré) : rien à "reconnaître", voir la doc du
            // champ — n'importe quelle jointure future suit le chemin normal (`upsert_fighter`).
            pending_restored_joins: HashMap::new(),
            suspended: false,
            started_at_ms,
            loot: Vec::new(),
            kamas_gained: 0,
            xp_gained_total: 0,
            ended_at_time: None,
            ended_at_ms: None,
            challenges_passed: 0,
            challenges_failed: 0,
        });
    }

    /// Réinjecte un combat encore en cours retrouvé sur disque (voir `fight_store`, appelé une
    /// seule fois par `Engine::with_stores` avant tout premier lot ingéré) — reconstruit
    /// uniquement l'index nom→lignes (`fighter_index`) nécessaire pour que les dégâts/soins À
    /// VENIR continuent de créditer les combattants déjà affichés plutôt que d'en recréer des
    /// doublons ; le reste de l'état d'attribution (file d'initiative, sièges) repart neuf — voir
    /// la doc de module de `fight_store` pour le raisonnement complet de cet écart assumé.
    fn restore_fight(&mut self, fight: FightSnapshot) {
        let fight_id = fight.fight_id;
        let started_at_ms = fight.started_at_ms;
        let mut fighter_index: HashMap<String, Vec<usize>> = HashMap::new();
        // Un jeton par combattant déjà restauré (voir la doc de `pending_restored_joins`) : le
        // rattrapage qui va suivre (replay de `wakfu.log` depuis le début, voir `Tailer::poll`)
        // revoit forcément ces mêmes lignes `[_FL_]` avant d'atteindre du contenu réellement
        // nouveau — sans ce budget, chacune d'elles serait traitée comme une jointure inédite et
        // dupliquerait ce combattant déjà affiché.
        let mut pending_restored_joins: HashMap<String, usize> = HashMap::new();
        for (idx, fighter) in fight.fighters.iter().enumerate() {
            fighter_index
                .entry(fighter.name.clone())
                .or_default()
                .push(idx);
            *pending_restored_joins
                .entry(fighter.name.clone())
                .or_insert(0) += 1;
        }
        self.fights.insert(
            fight_id,
            FightWorking {
                snapshot: fight,
                fighter_index,
                // Les identifiants ne sont pas persistés (voir la doc du champ) : le rattrapage
                // qui suit les réinscrit en consommant les jetons ci-dessus.
                fighter_ids_seen: std::collections::HashSet::new(),
                pending_restored_joins,
                suspended: false,
                resolved_enemies: std::collections::HashSet::new(),
                initiative_seats: Vec::new(),
                initiative_cursor: 0,
                last_turn_actor: None,
                last_resolved_seat_by_name: HashMap::new(),
                // Comme le reste de l'état d'attribution (file d'initiative, sièges), pas
                // persisté par `fight_store` — repart de la convention de départ du web (`1`),
                // écart mineur assumé (un combat restauré en cours de tour sous-compte le tour
                // déjà entamé avant le redémarrage, cas rare comme le reste de cette fonction).
                turn_count: 1,
                turn_seats_seen: std::collections::HashSet::new(),
                summon_names: std::collections::HashSet::new(),
                fled_names: std::collections::HashSet::new(),
                // Correctif du 2026-09-04 : désormais persisté par `fight_store` via
                // `FightSnapshot::started_at_ms` (voir sa doc et celle de
                // `FightWorking::started_at_ms` pour l'incident réel qu'un simple `0` en dur
                // causait). Ne retombe sur `0` que pour un fichier `fight-*.json` écrit par une
                // version antérieure de l'overlay, sans ce champ (`#[serde(default)]`).
                started_at_ms,
                loot: Vec::new(),
                kamas_gained: 0,
                xp_gained_total: 0,
                // Un combat restauré est TOUJOURS `ongoing` (voir `fight_store::save_fight`, qui ne
                // persiste jamais un combat déjà terminé) : jamais de vraie fin à restaurer ici.
                ended_at_time: None,
                ended_at_ms: None,
                challenges_passed: 0,
                challenges_failed: 0,
            },
        );
    }

    /// Ajoute TOUJOURS une nouvelle ligne — plus de fusion des combattants homonymes (voir
    /// `InitiativeSeat` : la distinction entre plusieurs instances d'un même nom se fait
    /// maintenant à l'attribution des dégâts/soins, pas ici). Renvoie l'index de la ligne créée
    /// dans `snapshot.fighters`, utile au repli défensif de `fighter_mut`.
    fn upsert_fighter(
        &mut self,
        fight_id: i64,
        name: &str,
        is_ally: bool,
        class_name: Option<String>,
        gender: Gender,
        breed: Option<i64>,
    ) -> usize {
        let fight = self
            .fights
            .get_mut(&fight_id)
            .expect("ensure_fight doit toujours être appelé avant upsert_fighter");
        let idx = fight.snapshot.fighters.len();
        fight.snapshot.fighters.push(FighterDamage {
            name: name.to_string(),
            is_ally,
            total_damage: 0,
            total_heal: 0,
            total_armor: 0,
            class_name,
            gender,
            xp_gained: 0,
            spells: HashMap::new(),
            heal_spells: HashMap::new(),
            armor_spells: HashMap::new(),
            turn_spells: Default::default(),
            is_ko: false,
            last_turn_casts: Vec::new(),
            last_turn: 0,
            breed,
        });
        fight
            .fighter_index
            .entry(name.to_string())
            .or_default()
            .push(idx);
        idx
    }

    /// Combattant à créditer pour une ligne de dégâts/soin dont l'attaquant est nommé `name` —
    /// résout via la file d'initiative (voir `InitiativeSeat`/`FightWorking::resolve_next_actor`)
    /// le SIÈGE précis à créditer quand `name` est porté par plusieurs combattants du même combat,
    /// en s'appuyant sur le dernier sort lancé par ce nom (`last_resolved_seat_by_name`, mis à jour
    /// par `register_fight_turn`, JAMAIS ici) — miroir de `StatsStoreService.apply()`, cas
    /// `'damage'`/`'heal'` (`lastResolvedSeatByName.get(entry.attacker) ?? entry.attacker`).
    ///
    /// Écart assumé avec le web pour le repli (aucun sort encore vu pour ce nom ce combat) : le
    /// web retombe sur une clé "nom brut" qui, pour un nom AMBIGU, ne correspond à AUCUNE ligne de
    /// `buildEntityDamageRows` — ces dégâts sont donc silencieusement perdus côté web. Ici, plus
    /// simple et strictement meilleur : repli sur la PREMIÈRE instance jointe de ce nom, jamais de
    /// dégâts perdus.
    ///
    /// **Un attaquant que ce combat n'a jamais vu rejoindre ne crédite personne et n'est JAMAIS
    /// ajouté** (2026-09-23, décision utilisateur, bug réel en multi-compte). Jusqu'ici ce chemin
    /// l'ajoutait « défensivement », sans classe, au motif qu'un combat déjà en cours à la
    /// connexion aurait pu en manquer la jointure — hypothèse caduque : le rattrapage rejoue
    /// `wakfu.log` depuis le début (`Tailer::poll`) et un combat restauré du disque rapporte ses
    /// combattants avec lui (`restore_fight`). Ce qui arrivait réellement par là, c'était une
    /// ligne de dégâts d'un AUTRE combat concurrent, mal routée par le parser vers un combat qui
    /// venait de démarrer et où personne n'avait encore agi — résolue avec un `lastCast` vide,
    /// elle portait l'attaquant « Inconnu » et créait une ligne « Inconnu » dans le panneau. Le
    /// routage lui-même est corrigé côté parser (`mostRecentlyActiveFight`, `log-parser.ts`) ;
    /// cette garde reste la seconde ligne de défense : aucune entité ne naît dans un combat
    /// autrement que par sa jointure `[_FL_]`, une invocation comprise.
    ///
    /// `None` si `name` est une invocation connue de ce combat (`FightWorking::summon_names`) —
    /// miroir du filtre `summonNames` de `addDamage`/`ensurePresent` côté web : ses actions dont
    /// l'attaquant n'a PAS été réattribué à son invocateur par le parser (repli `resolveEffectTail`
    /// le plus profond, voir `log-parser.ts`) ne créditent personne, plutôt que de créer une ligne
    /// pour l'invocation elle-même (voir la doc de module, cas `FighterJoined`).
    fn fighter_mut(&mut self, fight_id: i64, name: &str, time: &str) -> Option<&mut FighterDamage> {
        // Correctif du 2026-09-04 : horodatage de LA LIGNE COURANTE (dégâts/soin), pas `0` (epoch
        // 1970) — ce chemin est un pur filet défensif (un combat déjà en cours au moment de la
        // connexion, jamais vu `FighterJoined`, voir la doc ci-dessus), mais un `0` en dur ici
        // produisait exactement le même `duration_ms` aberrant (dépassement `integer` 32 bits côté
        // serveur, voir la doc de `FightWorking::started_at_ms`) que le cas `restore_fight` déjà
        // corrigé — un combat démarré AVANT que l'overlay ne le voie a nécessairement débuté un peu
        // avant cette toute première ligne de dégâts/soin résolue, ce qui reste une bien meilleure
        // approximation que l'epoch.
        let started_at_ms = self.date_tracker.full_timestamp_ms(time);
        self.ensure_fight(fight_id, started_at_ms);

        let known_idx = {
            let fight = self
                .fights
                .get(&fight_id)
                .expect("ensure_fight vient de garantir sa présence");
            if fight.summon_names.contains(&name.to_lowercase()) {
                return None;
            }
            fight
                .last_resolved_seat_by_name
                .get(name)
                .copied()
                .or_else(|| {
                    fight
                        .fighter_index
                        .get(name)
                        .and_then(|ids| ids.first().copied())
                })
        };
        let Some(idx) = known_idx else {
            tracing::debug!(
                fight_id,
                "action d'un attaquant jamais vu rejoindre ce combat, ignorée"
            );
            return None;
        };

        let fight = self
            .fights
            .get_mut(&fight_id)
            .expect("ensure_fight vient de garantir sa présence");
        Some(&mut fight.snapshot.fighters[idx])
    }

    /// Purge le(s) plus ancien(s) combat(s) **terminé(s)** (jamais `ongoing`) au-delà de
    /// `MAX_TRACKED_FIGHTS` — voir la constante. `fight_id` croissant comme proxy d'ancienneté.
    fn prune_ended_fights(&mut self) {
        while self.fights.len() > MAX_TRACKED_FIGHTS {
            let oldest_ended = self
                .fights
                .iter()
                .filter(|(_, f)| !f.snapshot.ongoing)
                .map(|(id, _)| *id)
                .min();
            match oldest_ended {
                Some(id) => {
                    self.fights.remove(&id);
                }
                None => break, // plus rien à purger sans toucher un combat en cours
            }
        }
    }

    fn snapshot(&self) -> SessionSnapshot {
        let mut fights: Vec<FightSnapshot> =
            self.fights.values().map(|f| f.snapshot.clone()).collect();
        fights.sort_by_key(|f| f.fight_id);
        SessionSnapshot {
            totals: self.totals,
            fights,
            recent_loot: self.recent_loot.clone(),
        }
    }
}

/// Construit l'événement d'historique d'un achat (marchand/HDV classique, ou récupération de
/// kamas HDV via `HDV_KAMAS_SALE_ITEM`) — factorisé entre les deux appelants (`SessionState::
/// apply`, préambule achat ; `flush_pending_hdv_kama_gain`) : même construction de payload, seule
/// la provenance de `item`/`quantity`/`total_cost` diffère. Miroir de `HistorySyncService.
/// recordPurchase`.
/// Construit l'événement d'historique d'une extraction de pacte — miroir de
/// `HistorySyncService.recordPactExtraction`.
fn build_pact_sync_event(
    batch: &PactBatch,
    occurred_at_ms: i64,
    ctx: ApplyContext<'_>,
) -> SyncEvent {
    let signature_items: Vec<(String, i64)> = batch
        .items
        .iter()
        .map(|(_, name, quantity)| (name.clone(), *quantity))
        .collect();
    let signature = pact_extraction_signature(&batch.first_time, &signature_items);
    let items = batch
        .items
        .iter()
        .map(|(_, name, quantity)| {
            let (item_id, item_name) = item_payload(ctx.catalog, name);
            PactExtractionItemPayload {
                item_id,
                item_name,
                quantity: *quantity,
            }
        })
        .collect();
    SyncEvent {
        kind: HistoryEventKind::Pact,
        signature,
        payload: HistoryPayload::PactExtraction(PactExtractionPayload {
            occurred_at: format_iso_utc(occurred_at_ms),
            game_server: ctx.game_server.map(str::to_string),
            items,
        }),
    }
}

fn build_purchase_sync_event(
    item: &str,
    quantity: i64,
    total_cost: i64,
    time: &str,
    occurred_at_ms: i64,
    ctx: ApplyContext<'_>,
) -> SyncEvent {
    let signature = purchase_signature(time, item, quantity, total_cost);
    let (item_id, item_name) = item_payload(ctx.catalog, item);
    SyncEvent {
        kind: HistoryEventKind::Purchase,
        signature,
        payload: HistoryPayload::Purchase(PurchasePayload {
            item_id,
            item_name,
            quantity,
            total_cost,
            occurred_at: format_iso_utc(occurred_at_ms),
            game_server: ctx.game_server.map(str::to_string),
        }),
    }
}

/// Noms des ennemis d'un combat, dans l'ordre de jonction — entrée commune de
/// `dungeon_run::find_dungeon_for_enemies`/`enemy_composition_key`/`CatalogIndex::
/// find_monster_is_archi` partout où ce module en a besoin (résolution de donjon, regroupement de
/// runs). Facturé une seule fois plutôt que dupliqué à chaque site d'appel.
fn fight_enemy_names(fight: &FightWorking) -> Vec<String> {
    fight
        .snapshot
        .fighters
        .iter()
        .filter(|f| !f.is_ally)
        .map(|f| f.name.clone())
        .collect()
}

/// Paires `(nom, instanceIndex)` dans l'ordre de jonction — même calcul que celui fait pour
/// `FightParticipantPayload` dans `build_fight_sync_event` (`instance_seen`), mais isolé ici pour
/// pouvoir obtenir la signature d'un combat SANS construire tout son payload — nécessaire pour
/// calculer la signature du combat REPRÉSENTATIF d'un run avant de rebâtir ses éventuels siblings
/// (voir `SessionState::resolve_dungeon_assignment`).
fn fight_signature_participants(fight: &FightWorking) -> Vec<(String, i64)> {
    let mut instance_seen: HashMap<String, i64> = HashMap::new();
    fight
        .snapshot
        .fighters
        .iter()
        .map(|fighter| {
            let counter = instance_seen.entry(fighter.name.clone()).or_insert(0);
            let idx = *counter;
            *counter += 1;
            (fighter.name.clone(), idx)
        })
        .collect()
}

/// Signature de contenu d'UN combat, indépendamment de son assignation de donjon — miroir de
/// `HistorySyncService.runSignature`. Recalculable pour n'importe quel combat encore présent dans
/// `SessionState::fights`, à condition de connaître son heure de fin et son résultat (voir
/// `FightWorking::ended_at_time`) — c'est ce qui permet de retrouver, longtemps après coup, LA MÊME
/// chaîne que celle produite à l'origine par `build_fight_sync_event` pour ce combat.
fn fight_own_signature(fight: &FightWorking, time: &str, won: bool) -> String {
    let participants = fight_signature_participants(fight);
    fight_signature(time, fight.snapshot.fight_id, won, &participants)
}

/// Construit l'événement d'historique d'un combat terminé — appelé pour le combat qui vient de se
/// terminer (`CombatEnd`, voir `SessionState::apply`) ET pour chaque SIBLING d'un run de donjon
/// tout juste découvert (voir `resolve_dungeon_assignment`) : `time`/`won`/`end_ms` sont alors ceux
/// D'ORIGINE de ce sibling (voir `FightWorking::ended_at_time`/`ended_at_ms`), jamais ceux du
/// combat qui a déclenché le nouveau regroupement.
///
/// `dungeon` est résolu par l'APPELANT, jamais recalculé ici (voir `resolve_dungeon_assignment`) :
/// `None` hors donjon ; `Some((id, None))` pour un combat qui contient LUI-MÊME son donjon (sa
/// propre signature, calculée plus bas, sert alors de graine de run) ; `Some((id, Some(sig)))`
/// pour un combat appartenant à un run dont un AUTRE combat (le boss, plus récent) est le
/// représentant — `sig` est alors LA signature de ce représentant, partagée par tout le run.
///
/// `instanceIndex` recalculé ici par ordre de jonction (le Nᵉ combattant partageant ce nom obtient
/// l'index N-1) : suffisant pour distinguer des homonymes dans la signature/le payload, sans
/// dépendre de `FightWorking::fighter_index` (déjà utilisé pour un besoin différent, l'attribution
/// des dégâts par siège d'initiative — voir sa doc). `turns` vient de `FightWorking::turn_count`
/// (voir `register_fight_turn`).
/// Une ventilation par sort (dégâts, soin ou armure — les trois ont la même forme, voir
/// `FighterDamage::spells`) telle que le serveur l'attend. Triée par nom de sort pour un résultat
/// déterministe (`HashMap` n'a pas d'ordre stable), utile aux tests et sans importance pour le
/// serveur, qui n'indexe jamais par position.
fn spell_payloads(
    spells: &HashMap<String, HashMap<String, i64>>,
    turns: &SpellTurns,
) -> Vec<FightSpellPayload> {
    let mut payloads: Vec<FightSpellPayload> = spells
        .iter()
        .map(|(spell, by_element)| FightSpellPayload {
            spell: spell.clone(),
            total: by_element.values().sum(),
            by_element: by_element.clone(),
            by_turn: turns
                .get(spell)
                .into_iter()
                .flatten()
                .map(|(turn, by_element)| FightSpellTurnPayload {
                    turn: *turn,
                    total: by_element.values().sum(),
                    by_element: by_element.clone(),
                })
                .collect(),
        })
        .collect();
    payloads.sort_by(|a, b| a.spell.cmp(&b.spell));
    payloads
}

fn build_fight_sync_event(
    fight: &FightWorking,
    time: &str,
    won: bool,
    end_ms: i64,
    ctx: ApplyContext<'_>,
    dungeon: Option<(i64, Option<String>)>,
) -> SyncEvent {
    let mut instance_seen: HashMap<String, i64> = HashMap::new();
    let mut sig_participants: Vec<(String, i64)> =
        Vec::with_capacity(fight.snapshot.fighters.len());
    let participants: Vec<FightParticipantPayload> = fight
        .snapshot
        .fighters
        .iter()
        .map(|fighter| {
            let counter = instance_seen.entry(fighter.name.clone()).or_insert(0);
            let instance_index = *counter;
            *counter += 1;
            sig_participants.push((fighter.name.clone(), instance_index));

            // `defeated`/`fled` se calculent de la MÊME façon pour les deux camps — miroir de
            // `buildEntityDamageRows` (`stats-store.service.ts`), qui ne consulte jamais le camp :
            // `registerFightDefeat`/`registerFightFlee` alimentent `defeatedInstanceCounts`/
            // `fledInstanceCounts` pour tout combattant, allié compris. Jusqu'au 2026-09-17, cette
            // branche renvoyait `(false, false)` dès que `is_ally` : l'état KO des personnages du
            // joueur ne quittait jamais l'overlay (colonne `fight_participants.defeated` toujours
            // `false` pour un allié), et un combat rechargé depuis l'archive du compte affichait
            // toute l'équipe debout — alors que la même partie jouée avec le client web le
            // transmettait correctement.
            //
            // `is_ko` compte au même titre que `resolved_enemies` : les deux sont posés ensemble
            // par `EnemyDefeated` (voir `apply`), mais `is_ko` seul survit à un redémarrage de
            // l'overlay en plein combat (persisté par `fight_store`, alors que `restore_fight`
            // repart d'un `resolved_enemies` vide). Un combattant qui a FUI n'est jamais compté
            // vaincu, même résolu (`EnemyFled` pose `resolved_enemies` sans poser `is_ko`).
            let lower = fighter.name.to_lowercase();
            let fled = fight.fled_names.contains(&lower);
            let defeated = !fled && (fighter.is_ko || fight.resolved_enemies.contains(&lower));
            // Un allié n'a jamais d'id monstre (aucun monstre ne porte un nom de personnage) —
            // miroir de `HistorySyncService.monsterId`, appelé côté web UNIQUEMENT pour `side ===
            // 'enemy'`.
            let monster_id = if fighter.is_ally {
                None
            } else {
                ctx.catalog.and_then(|c| c.find_monster_id(&fighter.name))
            };
            // Les trois ventilations par sort — voir `FighterDamage::spells`/`heal_spells`/
            // `armor_spells` et `spell_payloads`.
            let spells = spell_payloads(&fighter.spells, &fighter.turn_spells.damage);
            let heal_spells = spell_payloads(&fighter.heal_spells, &fighter.turn_spells.heal);
            let armor_spells = spell_payloads(&fighter.armor_spells, &fighter.turn_spells.armor);
            FightParticipantPayload {
                side: if fighter.is_ally {
                    FightSide::Ally
                } else {
                    FightSide::Enemy
                },
                name: fighter.name.clone(),
                monster_id,
                instance_index,
                class_name: fighter.class_name.clone(),
                damage: fighter.total_damage,
                defeated,
                fled,
                spells,
                heal: fighter.total_heal,
                armor: fighter.total_armor,
                heal_spells,
                armor_spells,
                xp_gained: fighter.xp_gained,
            }
        })
        .collect();

    // Dégâts de l'équipe du joueur : la somme des lignes classées alliées, jamais les deux camps
    // ensemble (mélangerait dégâts subis et infligés) — miroir exact de `HistorySyncService.
    // recordFight` (`totalDamage`) côté web.
    let total_damage: i64 = participants
        .iter()
        .filter(|p| p.side == FightSide::Ally)
        .map(|p| p.damage)
        .sum();
    let loot = fight
        .loot
        .iter()
        .map(|(name, quantity)| {
            let (item_id, item_name) = item_payload(ctx.catalog, name);
            FightLootPayload {
                item_id,
                item_name,
                quantity: *quantity,
            }
        })
        .collect();
    let signature = fight_signature(time, fight.snapshot.fight_id, won, &sig_participants);
    let duration_ms = (end_ms - fight.started_at_ms).max(0);

    // `dungeon_run_signature` : quand aucune graine n'est forcée par l'appelant (`Some((id,
    // None))` — ce combat est son PROPRE représentant, voir la doc ci-dessus), sa graine est
    // directement SA PROPRE signature, jamais recalculée séparément.
    let (dungeon_id, dungeon_run_signature) = match dungeon {
        Some((id, Some(run_signature))) => (Some(id), Some(run_signature)),
        Some((id, None)) => (Some(id), Some(signature.clone())),
        None => (None, None),
    };

    SyncEvent {
        kind: HistoryEventKind::Fight,
        signature,
        payload: HistoryPayload::Fight(FightPayload {
            fight_id: Some(fight.snapshot.fight_id),
            started_at: format_iso_utc(fight.started_at_ms),
            duration_ms: Some(duration_ms),
            won,
            turns: fight.turn_count,
            total_damage,
            xp_gained: fight.xp_gained_total,
            kamas_gained: Some(fight.kamas_gained),
            game_server: ctx.game_server.map(str::to_string),
            dungeon_id,
            dungeon_run_signature,
            challenges_passed: fight.challenges_passed,
            challenges_failed: fight.challenges_failed,
            participants,
            loot,
        }),
    }
}

/// Construit l'événement d'historique d'un échange — miroir de `registerTrade`
/// (`stats-store.service.ts`) : le personnage "en face" (`peerName`) est celui des deux côtés qui
/// n'appartient PAS au roster déclaré (`self_name`) ; `None` si les deux côtés appartiennent au
/// roster (échange entre deux comptes du même joueur, pas un vrai échange avec un tiers) ; repli
/// sur le premier côté comme "soi" si NI L'UN NI L'AUTRE n'est reconnu (roster pas encore chargé,
/// ou personnage pas déclaré) — même choix stable que le web plutôt que de ne rien enregistrer.
fn build_trade_sync_event(
    time: &str,
    sides: &[crate::model::TradeSide; 2],
    occurred_ms: i64,
    ctx: ApplyContext<'_>,
) -> Option<SyncEvent> {
    let [a, b] = sides;
    let a_is_self = ctx.roster.is_some_and(|r| r.find(&a.player_name).is_some());
    let b_is_self = ctx.roster.is_some_and(|r| r.find(&b.player_name).is_some());
    if a_is_self && b_is_self {
        return None;
    }
    let (self_side, other_side) = if b_is_self { (b, a) } else { (a, b) };

    let mut items = Vec::with_capacity(self_side.items.len() + other_side.items.len());
    let mut sig_items = Vec::with_capacity(items.capacity());
    for item in &other_side.items {
        let (item_id, item_name) = item_payload(ctx.catalog, &item.name);
        items.push(TradeItemPayload {
            direction: TradeDirection::Acquired,
            item_id,
            item_name,
            quantity: item.quantity,
        });
        sig_items.push((TradeDirection::Acquired, item.name.clone(), item.quantity));
    }
    for item in &self_side.items {
        let (item_id, item_name) = item_payload(ctx.catalog, &item.name);
        items.push(TradeItemPayload {
            direction: TradeDirection::Given,
            item_id,
            item_name,
            quantity: item.quantity,
        });
        sig_items.push((TradeDirection::Given, item.name.clone(), item.quantity));
    }

    let signature = trade_signature(
        time,
        &other_side.player_name,
        &self_side.player_name,
        other_side.kamas,
        self_side.kamas,
        &sig_items,
    );

    Some(SyncEvent {
        kind: HistoryEventKind::Trade,
        signature,
        payload: HistoryPayload::Trade(TradePayload {
            peer_name: other_side.player_name.clone(),
            self_name: self_side.player_name.clone(),
            occurred_at: format_iso_utc(occurred_ms),
            kamas_acquired: other_side.kamas,
            kamas_given: self_side.kamas,
            game_server: ctx.game_server.map(str::to_string),
            items,
        }),
    })
}

/// Frontière métier complète (§2 du plan) : `LineBatch` → `LogEntry` (QuickJS) → `SessionSnapshot`
/// (agrégation Rust). Un thread dédié le possède (§3) ; jamais partagé entre threads directement,
/// voir `overlay-ui` (`engine_thread`) pour le câblage réel (`ArcSwap<SessionSnapshot>` publié vers l'UI).
pub struct Engine {
    parser: crate::quickjs_engine::LogParserEngine,
    state: SessionState,
    /// `true` tant que le dernier lot ingéré faisait partie d'un rattrapage (voir
    /// `LineBatch::is_initial_load`) — sert à ne réinitialiser le parser et l'état de session
    /// qu'au tout **premier** lot d'un nouveau rattrapage, jamais entre deux lots d'un même
    /// rattrapage qui continuent la même séquence logique (un combat, ou même une seule ligne
    /// multi-lignes, peut s'étaler sur plusieurs `LineBatch` à cause de `MAX_BATCH_LINES`).
    in_initial_sweep: bool,
    /// `true` dès que `state` a été initialisé une première fois par `ingest_batch` — sert à NE
    /// PLUS jamais vider `state` lors d'un rattrapage ULTÉRIEUR (voir `ingest_batch`).
    ///
    /// Régression réelle (retour utilisateur 2026-09-02, vidéo à l'appui) : `wakfu.log` peut être
    /// remplacé par un fichier neuf **en cours de partie** (rotation à date fixe côté client
    /// Wakfu), et le fichier rotaté ne rejoue PAS l'historique déjà lu — confirmé par la vidéo,
    /// où le panneau Combat perd tous ses alliés/ennemis pile au moment où
    /// `overlay_ingest::tailer` logue « rotation/troncature détectée », alors que le combat était
    /// toujours en cours en jeu. `Tailer::poll` (voir sa doc) marque cette relecture avec
    /// `is_initial_load: true` — EXACTEMENT le même signal qu'un tout premier lancement contre un
    /// `wakfu.log` déjà volumineux — ce qui déclenchait avant ce champ le même
    /// `state = SessionState::default()` que pour un vrai premier rattrapage, effaçant à tort un
    /// combat encore actif. Ce champ distingue les deux cas : au tout premier rattrapage, `state`
    /// est de toute façon déjà vide (le reset est un no-op) ; à toute rotation SUIVANTE, `state`
    /// contient un vécu de session légitime (combats en cours, totaux) qui doit survivre — seul le
    /// PARSER (contexte transitoire QuickJS, resynchronisation avec la position de lecture) a
    /// besoin d'être réinitialisé, jamais `state`.
    state_initialized: bool,
    /// Roster déclaré par l'utilisateur (compte, lot L4) — délibérément PORTÉ PAR `Engine`, pas
    /// par `SessionState` : ce dernier est entièrement recréé à chaque nouveau rattrapage
    /// (`SessionState::default()` ci-dessous), ce qui effacerait le roster à chaque
    /// reconnexion/rotation de `wakfu.log` si on le stockait là.
    roster: Option<RosterIndex>,
    /// Catalogue (lot L3) — PORTÉ PAR `Engine`, même raison que `roster` ci-dessus. Copie
    /// indépendante de celle relayée à `self.parser` (`quickjs_engine::LogParserEngine::catalog`,
    /// interne, utilisée uniquement pour `hostIsKnownMonsterName`) : celle-ci sert à résoudre
    /// `monsterId`/`itemId`/`dungeonId` (L5, §7.1) au moment de construire un `SyncEvent`, un
    /// besoin que `SessionState` (recréé à chaque rattrapage) ne peut pas porter lui-même.
    catalog: Option<std::sync::Arc<CatalogIndex>>,
    /// Référentiel des donjons — voir `set_dungeons`. `None` tant que rien ne l'a chargé : c'est
    /// le cas de PRODUCTION aujourd'hui (voir la doc de `set_dungeons`), pas une erreur — laisse
    /// simplement `dungeon_id`/`dungeon_run_signature` à `None` sur tout `FightPayload` construit
    /// (voir `build_fight_sync_event`, qui tolère déjà ce champ absent).
    dungeons: Option<std::sync::Arc<DungeonIndex>>,
    /// Dernier personnage du roster déclaré reconnu dans le log (allié confirmé à un
    /// `FighterJoined`, ou côté "soi" d'un `TradeCompleted`) — miroir de `GameServerService.
    /// lastKnownCharacter` : PORTÉ PAR `Engine`, jamais recréé avec `SessionState` (une rotation
    /// mid-session ne doit pas faire disparaître le serveur déjà déduit avant elle). Voir
    /// `current_game_server`.
    last_known_character: Option<String>,
    /// Suivi (watchlist, §9) — même raison qu'au-dessus : un compteur doit survivre à un
    /// rattrapage, PORTÉ PAR `Engine` et jamais recréé avec `SessionState`. Voir `watchlist.rs`
    /// pour la frontière définitions (compte)/compteurs (local à l'overlay).
    watchlist: WatchlistState,
    /// Alertes de décompte à 0 (voir `WatchlistAlert`) accumulées depuis le dernier
    /// `drain_watchlist_alerts` — motif « drain » (comme `drainSyncEvents()` esquissé au §2.1 du
    /// plan pour le futur moteur headless) plutôt que de changer la signature d'`ingest_batch` :
    /// l'hôte (thread dédié `overlay-ui`) les récupère à son rythme, sans coupler cette API au
    /// détail de la watchlist.
    pending_alerts: Vec<crate::watchlist::WatchlistAlert>,
    /// Objets à son activé au ramassage (compte, §9 du plan « Alertes de drop » — cas
    /// `reason: 'loot'`, voir `profile.rs`) — même raison qu'au-dessus (`roster`/`watchlist`) :
    /// PORTÉ PAR `Engine`, jamais recréé avec `SessionState`. Indépendant de `watchlist` : ce
    /// n'est PAS la liste suivie, un objet peut avoir son son activé sans être suivi et
    /// réciproquement.
    sound_items: Vec<crate::profile::SoundItemEntry>,
    /// Alertes de ramassage (voir `LootAlert`) accumulées depuis le dernier `drain_loot_alerts` —
    /// même motif « drain » que `pending_alerts`, file SÉPARÉE : les deux mécanismes sont
    /// indépendants côté web (`LootAlertService` reçoit les deux, mais depuis deux déclencheurs
    /// distincts, voir `profile.rs`).
    pending_loot_alerts: Vec<crate::profile::LootAlert>,
    /// Recherches de chat du compte (clé `chatFilters`, voir `chat_alert.rs`) — PORTÉES PAR
    /// `Engine` comme `sound_items`, jamais recréées avec `SessionState`.
    chat_filters: Vec<crate::chat_alert::ChatFilter>,
    /// Alertes de chat (voir `ChatAlert`) accumulées depuis le dernier `drain_chat_alerts` —
    /// même motif « drain » que `pending_loot_alerts`, file SÉPARÉE : un troisième déclencheur,
    /// un troisième son, une troisième carte.
    pending_chat_alerts: Vec<crate::chat_alert::ChatAlert>,
    /// **Compter au suivi les objets récupérés de l'Hôtel de vente** — case « Activer la prise en compte des
    /// invendus de l'hôtel de vente » des Paramètres (retour utilisateur 2026-10-05).
    /// `false` par défaut : récupérer un objet qu'on avait soi-même mis en vente n'en fait pas un
    /// objet obtenu, et le compteur ne doit pas bouger. Seule la watchlist le consulte — le
    /// ramassage reste compté dans les totaux de session et peut toujours déclencher son alerte
    /// de drop. Voir `SessionState::last_loot_was_hdv_retrieval` pour la détection.
    ///
    /// Écart voulu avec le web, qui compte tout ramassage (`registerLoot`) et n'a pas l'option.
    track_hdv_retrievals: bool,
    /// Événements d'historique (combat/achat/échange) prêts à synchroniser, accumulés depuis le
    /// dernier `drain_sync_events` (L5, §7.1) — même motif « drain » que `pending_alerts`/
    /// `pending_loot_alerts`, file SÉPARÉE : l'hôte (`overlay-ui`) les relaie tels quels au thread
    /// Sync (§3 du plan, `overlay_sync::queue`), qui ne connaît que des payloads déjà sérialisés
    /// et ne rappelle jamais l'Engine. Contrairement aux deux files ci-dessus, alimentée aussi
    /// pendant un rattrapage (`is_initial_load`) : un combat/achat/échange déjà présent dans le
    /// fichier doit être renvoyé à chaque reconnexion (idempotence côté serveur via `clientKey`,
    /// voir la doc de `history.rs`), exactement comme `HistorySyncService` le fait côté web après
    /// `resetSessionState()`.
    pending_sync_events: Vec<SyncEvent>,
    /// Dossier de persistance des combats encore en cours (§9 du plan, voir `fight_store.rs`) —
    /// un fichier `fight-{fight_id}.json` par combat `ongoing`, mis à jour à chaque lot qui le
    /// touche (voir `ingest_batch`) et supprimé à sa fin (`CombatEnd`). Contrairement à `roster`/
    /// `watchlist`, ne porte aucun état en mémoire : simple chemin utilisé en lecture/écriture.
    fight_store_dir: PathBuf,
    /// Réussites de quête (lignes `! Achievement unlocked !`, voir `quest_lines`) regroupées en
    /// rafales, accumulées depuis le dernier `drain_quest_bursts` — même motif « drain ».
    pending_quest_bursts: Vec<crate::quest_lines::QuestBurst>,
    quest_collector: crate::quest_lines::BurstCollector,
    /// Les personnages du roster vus en jeu dans chaque combat en cours (titulaire et héros,
    /// jamais une invocation ni un compagnon piloté par l'IA), par `fight_id` — les candidats
    /// d'une réussite de quête close par ce combat. Une entrée par combat : deux instances du jeu
    /// écrivent dans le même `wakfu.log`, leurs combats s'entrelacent. Retirée au `End fight`
    /// (voir `collect_quest_lines`) ou à l'abandon du combat.
    fight_characters: HashMap<i64, Vec<String>>,
    /// Rafales closes en fin de lot sans `End fight` encore lu : la ligne de fin du combat peut
    /// arriver dans le lot suivant. Résolues au lot suivant, ou hors combat par
    /// `flush_quest_carry` passé `QUEST_CARRY_MS`.
    quest_carry: Vec<AwaitingQuestBurst>,
    /// Heure murale (ms) de mise en attente de `quest_carry`.
    quest_carry_since: i64,
}

/// Délai (horloge murale) au-delà duquel une rafale en attente d'un `End fight` est résolue hors
/// combat — voir `Engine::flush_quest_carry`. Supérieur à `FIGHT_END_WINDOW_MS`.
pub const QUEST_CARRY_MS: i64 = 4_000;

/// Une rafale de réussites close, pas encore rattachée à un combat (voir `collect_quest_lines`).
#[derive(Debug, Clone)]
struct AwaitingQuestBurst {
    quest_id: i64,
    at_ms: i64,
    count: u32,
    /// Heure (dans la journée, ms) de sa dernière ligne.
    last_ms: Option<i64>,
    /// Rang de sa première ligne dans la rafale d'origine (rafale partagée entre deux combats,
    /// voir `collect_quest_lines`) — garde les clés d'historique distinctes.
    ordinal_base: u32,
    announced: bool,
    initial: bool,
}

/// Une rafale rattachée : à un combat (`fight`, `played` = ses personnages) ou hors combat.
struct ResolvedQuestBurst {
    burst: AwaitingQuestBurst,
    fight: Option<i64>,
    played: Vec<String>,
}

impl Engine {
    pub fn new() -> Result<Self, crate::quickjs_engine::EngineError> {
        Self::with_stores(
            crate::watchlist::default_store_path(),
            crate::fight_store::default_store_dir(),
        )
    }

    /// Comme `new()`, avec un chemin de compteurs de suivi explicite (dossier de combats en cours
    /// laissé au défaut de production, voir `with_stores` pour un contrôle complet) — **PUBLIC MAIS
    /// RÉSERVÉ AUX TESTS D'INTÉGRATION** (`tests/*.rs`). `#[cfg(test)]` sur `watchlist::APP_NAME`
    /// ne protège que les tests INTERNES de ce crate (`src/watchlist.rs::tests`, compilés avec
    /// `cfg(test)` actif pour `overlay-engine` lui-même) : un test d'intégration est un crate
    /// SÉPARÉ qui dépend d'`overlay-engine` normalement, sans `cfg(test)` actif pour lui —
    /// `Engine::new()` y résout donc le VRAI chemin de production. Bug réel vécu en session
    /// (2026-09-01) : un test d'intégration a écrasé le fichier de compteurs réel de l'utilisateur
    /// (compteurs d'objets perdus) avant que ce constructeur n'existe — toujours passer par lui
    /// (avec un chemin de fichier temporaire) depuis `tests/`, jamais `Engine::new()`.
    pub fn with_watchlist_store(
        store_path: std::path::PathBuf,
    ) -> Result<Self, crate::quickjs_engine::EngineError> {
        Self::with_stores(store_path, crate::fight_store::default_store_dir())
    }

    /// Comme `new()`, avec un chemin de compteurs de suivi ET un dossier de combats en cours
    /// explicites — à utiliser depuis `tests/*.rs` dès qu'un test laisse un combat `ongoing` à la
    /// fin (voir la doc de `with_watchlist_store` : un test d'intégration qui appellerait `new()`
    /// ou `with_watchlist_store()` seul écrirait tout de même un `fight-{fight_id}.json` dans le
    /// VRAI dossier de combats de production).
    ///
    /// Restaure ici, avant tout premier lot ingéré, les combats encore persistés depuis un
    /// précédent process (voir `fight_store::load_ongoing_fights` et `SessionState::restore_fight`)
    /// — s'il y en a au moins un, `state_initialized` démarre à `true` : le tout premier lot ingéré
    /// (forcément marqué `is_initial_load`, que ce soit un vrai premier rattrapage ou la reprise
    /// après une rotation survenue overlay éteint) ne doit PAS vider `state`, exactement comme une
    /// rotation survenue en cours de process (voir la doc de `state_initialized`) — sinon la
    /// restauration serait immédiatement écrasée par le tout premier `ingest_batch`.
    pub fn with_stores(
        store_path: std::path::PathBuf,
        fight_store_dir: std::path::PathBuf,
    ) -> Result<Self, crate::quickjs_engine::EngineError> {
        let mut state = SessionState::default();
        let restored_fights = crate::fight_store::load_ongoing_fights(&fight_store_dir);
        let has_restored_fights = !restored_fights.is_empty();
        for fight in restored_fights {
            state.restore_fight(fight);
        }
        Ok(Self {
            parser: crate::quickjs_engine::LogParserEngine::new()?,
            state,
            in_initial_sweep: false,
            state_initialized: has_restored_fights,
            roster: None,
            catalog: None,
            dungeons: None,
            last_known_character: None,
            watchlist: WatchlistState::new(store_path),
            pending_alerts: Vec::new(),
            sound_items: Vec::new(),
            pending_loot_alerts: Vec::new(),
            chat_filters: Vec::new(),
            pending_chat_alerts: Vec::new(),
            track_hdv_retrievals: false,
            pending_sync_events: Vec::new(),
            fight_store_dir,
            pending_quest_bursts: Vec::new(),
            quest_collector: crate::quest_lines::BurstCollector::default(),
            fight_characters: HashMap::new(),
            quest_carry: Vec::new(),
            quest_carry_since: 0,
        })
    }

    /// Oublie la session — combats, totaux, ramassages récents — avant de relire un AUTRE
    /// `wakfu.log` depuis sa première ligne (`EngineCommand::ChangeLogPath` côté `overlay-ui`).
    ///
    /// **Pourquoi ce n'est pas le rattrapage qui s'en charge.** Un rattrapage ne vide `state`
    /// qu'au tout premier (voir `state_initialized`) : les suivants sont des rotations de
    /// `wakfu.log` en cours de partie, où le nouveau fichier ne rejoue PAS ce qui a déjà été lu,
    /// et où vider l'état effacerait un combat encore actif. Un changement de fichier demandé par
    /// l'utilisateur est l'inverse : le fichier est relu **en entier**, et tout ce qu'il contient
    /// s'ajouterait à ce que l'ancien avait déjà construit — le même combat, s'il s'agit du même
    /// fichier sous un autre chemin, y gagnerait un doublon de chaque combattant et un second
    /// crédit de chaque dégât (bug réel du 2026-09-12 : « Valider » dans la fenêtre Options
    /// renvoyait le chemin même inchangé, et chaque validation ajoutait une ligne d'allié au
    /// panneau Combat). L'hôte ne renvoie plus un chemin inchangé ; ceci couvre le vrai changement.
    ///
    /// Ce qui SURVIT, comme à un rattrapage : roster, catalogue, donjons, dernier personnage
    /// connu, compteurs de suivi, objets à son — tout ce que `Engine` porte hors de `state`, pour
    /// exactement cette raison (voir la doc de chaque champ). Les combats en cours persistés sur
    /// disque (`fight_store`) sont effacés avec eux : ils ne verraient jamais leur fin dans le
    /// nouveau fichier, et se feraient restaurer tels quels au prochain lancement.
    pub fn forget_session(&mut self) {
        for fight_id in self.state.fights.keys() {
            crate::fight_store::delete_fight(&self.fight_store_dir, *fight_id);
        }
        self.state = SessionState::default();
        self.state_initialized = false;
        self.in_initial_sweep = false;
    }

    /// Supprime du disque les combats en cours **abandonnés** (plus d'une journée sans une ligne
    /// de log, voir `fight_store::MAX_FIGHT_AGE`) et rend leur nombre — `EngineCommand::GameClosed`
    /// côté `overlay-ui`, envoyée quand la dernière fenêtre de jeu se ferme (2026-09-18).
    ///
    /// Ne touche pas à `state` : un combat abandonné y reste `ongoing` sans plus jamais bouger,
    /// comme avant, et ne sera simplement pas restauré au prochain lancement. Ce que cette purge
    /// borne, c'est la durée de vie sur disque des noms de ses combattants — le démarrage faisait
    /// déjà ce ménage, mais un overlay qui tourne plusieurs jours n'y repasse jamais
    /// (`docs/analyse-rgpd.md` §3.3).
    pub fn prune_stale_fights(&mut self) -> usize {
        crate::fight_store::prune_stale_fights(&self.fight_store_dir)
    }

    /// Remplace le roster utilisé pour classer les alliés (voir `resolve_ally_class`) — appelé
    /// par l'hôte (`overlay-ui`) une fois l'auth/le fetch `GET /api/v1/settings` résolus, et à
    /// chaque nouveau fetch (roster modifié sur le compte). `None` = pas de roster connu (mode
    /// invité, ou pas encore récupéré) : la classification retombe entièrement sur `breed`. Ne
    /// touche PAS aux combats déjà en cours — un allié déjà rejoint garde la classe qu'il avait à
    /// sa jonction, comme le web (le roster n'est consulté qu'à `FighterJoined`).
    pub fn set_roster(&mut self, roster: Option<RosterIndex>) {
        self.roster = roster;
    }

    /// Relaie le catalogue (lot L3, `overlay_engine::catalog`) au parser QuickJS (voir
    /// `quickjs_engine.rs::LogParserEngine::set_catalog`) — protège `hostIsKnownMonsterName`
    /// contre un vrai monstre qui se révèle (mimique, brèche) confondu à tort avec une invocation
    /// (voir la doc de module). Appelé par l'hôte à chaque (re)chargement du catalogue, comme
    /// `set_roster`/`set_watchlist_entries` — n'affecte que les `FighterJoined` futurs, jamais un
    /// combat déjà résolu. Prend un `Arc` (voir sa doc côté `quickjs_engine.rs`), pas une valeur
    /// possédée : simple partage de référence avec l'`Arc<ArcSwap<CatalogIndex>>` déjà détenu par
    /// l'hôte, jamais de copie du catalogue entier.
    pub fn set_catalog(&mut self, catalog: std::sync::Arc<CatalogIndex>) {
        // Copie propre à `Engine`, distincte de celle relayée au parser juste après — voir la doc
        // du champ `catalog` ci-dessus (L5, résolution `monsterId`/`itemId`/`dungeonId`).
        self.catalog = Some(std::sync::Arc::clone(&catalog));
        self.parser.set_catalog(catalog);
    }

    /// Remplace le référentiel des donjons consulté pour l'assignation `dungeonId` (L5, §7.1 —
    /// voir `build_fight_sync_event`). **Non appelé en production aujourd'hui** : aucun code de
    /// `overlay-ui` ne charge encore `GET /api/v1/dungeons` (contrairement au catalogue) — brancher
    /// ce chargement est un petit lot dédié, volontairement laissé de côté ici pour ne toucher
    /// aucun fichier `overlay-ui` dans ce lot-ci (décision du mainteneur, 2026-09-02). Tant que
    /// cette méthode n'est pas appelée, `dungeon_id`/`dungeon_run_signature` restent `None` sur
    /// tout `FightPayload` construit — pas une régression, un statut assumé, comme `DungeonIndex`
    /// lui-même l'était déjà pour L3 (voir §12 du plan, statut L3 : « aucun panneau n'en a besoin
    /// aujourd'hui »).
    pub fn set_dungeons(&mut self, dungeons: std::sync::Arc<DungeonIndex>) {
        self.dungeons = Some(dungeons);
    }

    /// Code du serveur de jeu déduit du dernier personnage du roster reconnu dans le log — miroir
    /// de `GameServerService.activeServer` (voir `RosterIndex::find_game_server`). `None` tant
    /// qu'aucun personnage du roster n'a encore été reconnu (ou que son compte n'a pas de serveur
    /// déclaré) — jamais une valeur inventée, exactement comme côté web.
    fn current_game_server(&self) -> Option<String> {
        let roster = self.roster.as_ref()?;
        let character = self.last_known_character.as_deref()?;
        roster.find_game_server(character)
    }

    /// Met à jour `last_known_character` (voir `current_game_server`) si CETTE ligne notifie un
    /// personnage du roster déclaré — miroir de `GameServerService.noticeCharacter`, appelé côté
    /// web depuis `registerFighterJoin` (alliés confirmés uniquement, `!isControlledByAI`) et
    /// `registerTrade` (le côté "soi" de l'échange). Sans effet si aucun roster n'est connu, ou si
    /// aucun nom de cette ligne ne correspond à un personnage déclaré.
    fn notice_character(&mut self, entry: &LogEntry) {
        let Some(roster) = self.roster.as_ref() else {
            return;
        };
        match entry {
            LogEntry::FighterJoined {
                name,
                fight_id,
                is_controlled_by_ai: false,
                summoned_by: None,
                ..
            } if roster.find(name).is_some() => {
                self.last_known_character = Some(name.clone());
                // L'équipe de CE combat : un autre combat (autre instance du jeu) garde la sienne.
                let canonical = roster
                    .find(name)
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                let team = self.fight_characters.entry(*fight_id).or_default();
                if !team.contains(&canonical) {
                    team.push(canonical);
                }
            }
            LogEntry::FighterJoined {
                name,
                is_controlled_by_ai: false,
                ..
            } if roster.find(name).is_some() => {
                self.last_known_character = Some(name.clone());
            }
            LogEntry::TradeCompleted { sides, .. } => {
                for side in sides {
                    if roster.find(&side.player_name).is_some() {
                        self.last_known_character = Some(side.player_name.clone());
                    }
                }
            }
            _ => {}
        }
    }

    /// Remplace la liste des entrées suivies par celle renvoyée par le compte (voir
    /// `watchlist_from_settings_json`), en conservant les compteurs locaux déjà en cours pour
    /// toute entrée déjà connue (voir `WatchlistState::merge_config`). Appelé par l'hôte au même
    /// moment que `set_roster` — même source `GET /api/v1/settings`.
    pub fn set_watchlist_entries(&mut self, entries: Vec<WatchlistEntry>) {
        self.watchlist.merge_config(entries);
    }

    /// Remplace les **définitions** suivies par celles validées dans l'onglet « Suivi » de la
    /// fenêtre Options (2026-09-13) — voir
    /// [`WatchlistState::apply_definitions`](crate::watchlist::WatchlistState::apply_definitions)
    /// pour ce que « définitions » veut dire, et surtout pour pourquoi le `count` du brouillon est
    /// ignoré.
    ///
    /// **Distinct de `set_watchlist_entries`**, qui applique une liste chargée (config locale au
    /// démarrage, copie unique du compte) : celui-ci est ce que l'utilisateur vient de régler
    /// lui-même. Même distinction qu'entre `EngineCommand::AccountSettings` et
    /// `EngineCommand::SetAlertProfile`.
    ///
    /// `retirees` porte les entrées que l'édition a RETIRÉES — une entrée qui y figure et revient
    /// dans `definitions` a été supprimée puis recréée par l'utilisateur, son compteur ne la suit
    /// donc pas (voir `apply_definitions`, point 2).
    pub fn set_watchlist_definitions(
        &mut self,
        definitions: Vec<WatchlistEntry>,
        retirees: &[WatchlistEntry],
    ) {
        self.watchlist.apply_definitions(definitions, retirees);
    }

    /// **Vide la liste suivie sans rien écrire** — la déconnexion, voir
    /// [`WatchlistState::clear`](crate::watchlist::WatchlistState::clear).
    pub fn clear_watchlist(&mut self) {
        self.watchlist.clear();
    }

    /// Pose le groupe d'éléments suivis actif avant que la liste du compte ne descende — voir
    /// [`WatchlistState::set_group`](crate::watchlist::WatchlistState::set_group).
    pub fn set_watchlist_group(&mut self, group: String) {
        self.watchlist.set_group(group);
    }

    /// **Bascule sur un autre groupe d'éléments suivis** (2026-09-30) — voir
    /// [`WatchlistState::switch_group`](crate::watchlist::WatchlistState::switch_group).
    pub fn switch_watchlist_group(&mut self, group: String, definitions: Vec<WatchlistEntry>) {
        self.watchlist.switch_group(group, definitions);
    }

    /// Recale les compteurs gelés d'un groupe inactif sur ses nouvelles définitions — voir
    /// [`WatchlistState::redefine_group`](crate::watchlist::WatchlistState::redefine_group).
    pub fn redefine_watchlist_group(
        &mut self,
        group: &str,
        before: &[WatchlistEntry],
        after: &[WatchlistEntry],
        retirees: &[WatchlistEntry],
    ) {
        self.watchlist
            .redefine_group(group, before, after, retirees);
    }

    /// Oublie les compteurs d'un groupe supprimé — voir
    /// [`WatchlistState::forget_group`](crate::watchlist::WatchlistState::forget_group).
    pub fn forget_watchlist_group(&mut self, group: &str) {
        self.watchlist.forget_group(group);
    }

    /// `(groupe, définitions)` si les définitions vivantes ont changé depuis le dernier appel —
    /// voir [`WatchlistState::drain_definitions_changed`](crate::watchlist::WatchlistState::drain_definitions_changed).
    pub fn drain_watchlist_definitions(&mut self) -> Option<(String, Vec<WatchlistEntry>)> {
        self.watchlist.drain_definitions_changed()
    }

    /// **Pose le compteur d'une entrée suivie à la main** (2026-10-05) — la validation de la
    /// modale d'édition d'une tuile du bandeau. Voir
    /// [`WatchlistState::set_counter`](crate::watchlist::WatchlistState::set_counter) pour le
    /// bornage à l'échelle du mode, et pourquoi l'entrée est désignée par son identité plutôt que
    /// par son rang. Renvoie `false` si aucune entrée ne correspond plus.
    pub fn set_watchlist_counter(&mut self, name: &str, kind: WatchlistKind, count: i64) -> bool {
        self.watchlist.set_counter(name, kind, count)
    }

    /// Remplace la liste des objets à son activé au ramassage par celle renvoyée par le compte
    /// (voir `profile::sound_items_from_settings_json`) — appelé par l'hôte au même moment que
    /// `set_roster`/`set_watchlist_entries` (même source `GET /api/v1/settings`). Contrairement à
    /// `set_watchlist_entries`, rien à conserver d'une précédente valeur : cette liste ne porte
    /// aucun état local (pas de compteur), un simple remplacement suffit.
    pub fn set_sound_items(&mut self, items: Vec<crate::profile::SoundItemEntry>) {
        self.sound_items = items;
    }

    /// Remplace les recherches de chat par celles renvoyées par le compte (clé `chatFilters`,
    /// voir `chat_alert::chat_filters_from_settings_json`) ou validées depuis l'onglet Chat —
    /// même principe que `set_sound_items` : aucun état local, un remplacement suffit.
    pub fn set_chat_filters(&mut self, filters: Vec<crate::chat_alert::ChatFilter>) {
        self.chat_filters = filters;
    }

    /// Voir `Engine::track_hdv_retrievals` — réglage local, posé par l'hôte au démarrage puis à
    /// chaque validation des Paramètres. Ne touche qu'aux ramassages À VENIR.
    pub fn set_track_hdv_retrievals(&mut self, track: bool) {
        self.track_hdv_retrievals = track;
    }

    pub fn chat_filters(&self) -> &[crate::chat_alert::ChatFilter] {
        &self.chat_filters
    }

    /// Vide et renvoie les alertes de chat accumulées depuis le dernier appel (voir
    /// `pending_chat_alerts`) — même usage que `drain_loot_alerts`, file séparée.
    pub fn drain_chat_alerts(&mut self) -> Vec<crate::chat_alert::ChatAlert> {
        std::mem::take(&mut self.pending_chat_alerts)
    }

    pub fn watchlist_entries(&self) -> &[WatchlistEntry] {
        self.watchlist.entries()
    }

    /// Vide et renvoie les alertes de décompte accumulées depuis le dernier appel (voir
    /// `pending_alerts`) — à appeler par l'hôte après chaque `ingest_batch` pour déclencher
    /// toast/son (§9 du plan, « Alertes de drop »). Vide dans l'immense majorité des appels.
    pub fn drain_watchlist_alerts(&mut self) -> Vec<crate::watchlist::WatchlistAlert> {
        std::mem::take(&mut self.pending_alerts)
    }

    /// Vide et renvoie les alertes de ramassage (son activé) accumulées depuis le dernier appel
    /// (voir `pending_loot_alerts`) — même usage que `drain_watchlist_alerts`, file séparée (voir
    /// la doc de `pending_loot_alerts`). Vide dans l'immense majorité des appels.
    pub fn drain_loot_alerts(&mut self) -> Vec<crate::profile::LootAlert> {
        std::mem::take(&mut self.pending_loot_alerts)
    }

    /// Vide et renvoie les événements d'historique accumulés depuis le dernier appel (voir
    /// `pending_sync_events`) — à appeler par l'hôte après chaque `ingest_batch` pour les relayer
    /// au thread Sync (§7.1 du plan, L5). Un lot volumineux peut en produire beaucoup d'un coup
    /// (rattrapage initial d'un `wakfu.log` déjà rempli d'historique).
    pub fn drain_sync_events(&mut self) -> Vec<SyncEvent> {
        std::mem::take(&mut self.pending_sync_events)
    }

    /// Ingère un lot déjà lu par `overlay-ingest`, met à jour l'état de session en place, et
    /// renvoie les `LogEntry` produits (utile pour un affichage brut — chat, journal — que ce
    /// premier slice de L2 n'agrège pas encore, voir le module `session`).
    pub fn ingest_batch(
        &mut self,
        batch: &overlay_ingest::LineBatch,
    ) -> Result<Vec<LogEntry>, crate::quickjs_engine::EngineError> {
        if batch.is_initial_load && !self.in_initial_sweep {
            // Nouveau rattrapage (reconnexion ou rotation, §5.3) : le PARSER repart toujours de
            // zéro (contexte transitoire QuickJS resynchronisé avec la position de lecture). La
            // watchlist n'est PAS réinitialisée ici (voir son champ ci-dessus) : ses compteurs
            // sont un suivi persistant, pas un état de combat.
            self.parser.reset()?;
            // `state`, en revanche, n'est vidé qu'au TOUT PREMIER rattrapage (voir
            // `state_initialized`) — jamais à une rotation ultérieure en cours de session, qui
            // effacerait à tort un combat encore actif (retour utilisateur 2026-09-02, vidéo à
            // l'appui : Wakfu ne rejoue pas l'historique déjà lu après rotation).
            if !self.state_initialized {
                self.state = SessionState::default();
                self.state_initialized = true;
            }
        }
        self.in_initial_sweep = batch.is_initial_load;

        // Combats touchés par CE lot (voir `entry_fight_id`) — persistés/supprimés sur disque une
        // fois le lot entier appliqué (§9 du plan, `fight_store.rs`), pas ligne par ligne : un
        // combat encaisse potentiellement des dizaines de lignes par lot, une écriture disque par
        // ligne serait un gaspillage sans rien apporter (seul l'état final du lot compte pour la
        // restauration après redémarrage).
        let mut touched_fight_ids = std::collections::HashSet::new();
        // Le lot est appliqué TRONÇON par tronçon, coupé à chaque ligne de coupure du client (voir
        // `is_client_cut_line`, 2026-09-13) : les lignes d'avant sont appliquées, puis tous les
        // combats en cours sont suspendus, puis les lignes d'après — l'ordre du log est respecté,
        // ce que le parser ne permettrait pas si la coupure était une entrée parmi d'autres (il ne
        // la connaît pas, et n'a pas à la connaître : elle ne décrit rien du jeu).
        let mut entries = Vec::new();
        let mut run_start = 0;
        for (index, line) in batch.lines.iter().enumerate() {
            if !Self::is_client_cut_line(line) {
                continue;
            }
            let run = self.parser.parse_lines(&batch.lines[run_start..index])?;
            for entry in &run {
                self.apply_entry(entry, batch.is_initial_load, &mut touched_fight_ids);
            }
            entries.extend(run);
            // Le parser vendu doit oublier ces combats en même temps que l'état de session : sans
            // ça, `resolveCurrentFightId` continue de rattacher au combat fantôme toute ligne sans
            // nom (butin, vente HDV) — c'est ainsi qu'une vente de 1,8 M kamas s'est retrouvée
            // créditée au combat suivant côté web (voir `LogParser.closeFight`). Un combat que le
            // personnage retrouve à la reconnexion est simplement recréé par la jointure `[_FL_]`
            // qui suit, des deux côtés.
            for fight_id in self.state.suspend_all_ongoing_fights(Self::line_time(line)) {
                if let Err(err) = self.parser.close_fight(fight_id) {
                    tracing::warn!(fight_id, %err, "le parser n'a pas pu oublier ce combat");
                }
            }
            // Une extraction de pacte ne survit pas au client fermé (incident du 2026-11-28 : une
            // fenêtre ouverte juste avant « UI Closed » captait le butin des combats du
            // surlendemain) — son lot part tel quel, la fenêtre se ferme.
            self.flush_pact_window(batch.is_initial_load);
            run_start = index + 1;
        }
        let run = self.parser.parse_lines(&batch.lines[run_start..])?;
        for entry in &run {
            self.apply_entry(entry, batch.is_initial_load, &mut touched_fight_ids);
        }
        entries.extend(run);
        self.collect_quest_lines(&batch.lines, batch.is_initial_load);
        // Un gain de kamas hors combat encore en attente de confirmation en fin de LOT n'a plus de
        // ligne suivante à attendre dans l'immédiat (la prochaine pourrait tarder, voire ne jamais
        // arriver avant une reconnexion) — committé maintenant plutôt que risqué de le perdre.
        // Miroir de `flushPendingHdvKamaGain()`, appelé au même moment côté web (fin d'`ingest()`).
        {
            let game_server = self.current_game_server();
            let ctx = ApplyContext {
                roster: self.roster.as_ref(),
                catalog: self.catalog.as_deref(),
                dungeons: self.dungeons.as_deref(),
                game_server: game_server.as_deref(),
                in_initial_sweep: batch.is_initial_load,
            };
            let mut flush_events = Vec::new();
            self.state
                .flush_pending_hdv_kama_gain(ctx, &mut flush_events);
            self.pending_sync_events.extend(flush_events);
        }
        // Voir la doc de `touched_fight_ids` ci-dessus : un combat absent de `self.state.fights`
        // ici a forcément déjà été purgé (`SessionState::prune_ended_fights`, sur `CombatEnd`) —
        // son fichier n'a alors plus rien à faire sur disque non plus. Les combats abandonnés sans
        // ligne (voir `SessionState::abandon_fight`) s'y ajoutent : plus `ongoing`, leur fichier
        // est supprimé — sans quoi le combat fantôme reviendrait au prochain démarrage.
        for fight_id in &self.state.abandoned_fight_ids {
            self.fight_characters.remove(fight_id);
        }
        touched_fight_ids.extend(self.state.abandoned_fight_ids.drain(..));
        for fight_id in touched_fight_ids {
            match self.state.fights.get(&fight_id) {
                Some(fight) if fight.snapshot.ongoing => {
                    crate::fight_store::save_fight(&self.fight_store_dir, &fight.snapshot);
                }
                _ => crate::fight_store::delete_fight(&self.fight_store_dir, fight_id),
            }
        }
        Ok(entries)
    }

    /// Une ligne de `wakfu.log` qui signifie que le client n'est plus en jeu — déconnexion propre
    /// (fermeture de la fenêtre, retour à la sélection de personnage), connexion perdue, ou
    /// démarrage du client (le seul signal qui reste après un plantage). Tout combat encore en
    /// cours à ce moment-là ne recevra jamais sa ligne `[FIGHT] End fight` : voir
    /// `SessionState::suspend_all_ongoing_fights`, et l'incident réel documenté sur
    /// `SessionState::abandon_fight`.
    ///
    /// Reconnue ICI, en Rust, plutôt que dans le parser JS partagé avec le web : ce dernier ne
    /// décrit que des faits de jeu, et une comparaison de sous-chaîne sur chaque ligne coûte moins
    /// qu'un passage supplémentaire par QuickJS.
    fn is_client_cut_line(line: &str) -> bool {
        const CLIENT_CUT_MARKERS: [&str; 3] = [
            // « Sending DisconnectionMessage to Servers. Reason : {UI Closed} »
            "Sending DisconnectionMessage to Servers",
            // « Connexion avec le serveur perdue ChannelHandlerContext(...) »
            "Connexion avec le serveur perdue",
            // Bannière de démarrage du client — « (com.ankamagames.wakfu.client.WakfuClient:284) -
            // Configuration loaded for region ... » et les lignes d'options JVM qui suivent.
            "com.ankamagames.wakfu.client.WakfuClient:",
        ];
        CLIENT_CUT_MARKERS
            .iter()
            .any(|marker| line.contains(marker))
    }

    /// Les rafales de réussites de quête accumulées depuis le dernier appel — voir
    /// `pending_quest_bursts`.
    pub fn drain_quest_bursts(&mut self) -> Vec<crate::quest_lines::QuestBurst> {
        std::mem::take(&mut self.pending_quest_bursts)
    }

    /// Résout hors combat les rafales restées en attente d'un `End fight` plus de
    /// `QUEST_CARRY_MS` (horloge murale) — à appeler quand aucun lot n'arrive, puis relayer
    /// `drain_quest_bursts`.
    pub fn flush_quest_carry(&mut self) {
        if self.quest_carry.is_empty()
            || crate::log_time::now_ms() - self.quest_carry_since < QUEST_CARRY_MS
        {
            return;
        }
        let resolved: Vec<ResolvedQuestBurst> = std::mem::take(&mut self.quest_carry)
            .into_iter()
            .map(|burst| ResolvedQuestBurst {
                burst,
                fight: None,
                played: Vec::new(),
            })
            .collect();
        self.finalize_quest_bursts(resolved, &std::collections::HashSet::new());
    }

    /// Lit les réussites de quête d'un lot (voir `quest_lines`) : une rafale par quête rendue,
    /// et une ligne d'historique par personnage.
    ///
    /// Le jeu écrit une ligne `! Achievement unlocked !` par personnage, sans nom, quelques
    /// millisecondes AVANT le `[FIGHT] End fight with id N` du combat qui l'a déclenchée. Deux
    /// instances du jeu partagent le même `wakfu.log` : une rafale est donc rattachée au combat
    /// dont la fin la suit de moins de `FIGHT_END_WINDOW_MS`, et ses candidats sont les
    /// personnages de CE combat. Sans fin de combat dans ce délai, la rafale est hors combat
    /// (PNJ) : l'interface la propose aux seuls personnages connectés.
    fn collect_quest_lines(&mut self, lines: &[String], is_initial_load: bool) {
        use crate::quest_lines::FIGHT_END_WINDOW_MS;
        let now_ms = crate::log_time::now_ms();
        let mut awaiting = std::mem::take(&mut self.quest_carry);
        let mut resolved = Vec::new();
        let mut announced = std::collections::HashSet::new();
        let mut last_quest = None;
        // Heure de la dernière ligne de la rafale ouverte dans le collecteur.
        let mut open_last_ms: Option<i64> = None;
        let mut batch_last_ms: Option<i64> = None;
        let close = |closed: Option<(i64, i64, u32)>,
                     last_ms: Option<i64>,
                     awaiting: &mut Vec<AwaitingQuestBurst>| {
            if let Some((quest_id, at_ms, count)) = closed {
                awaiting.push(AwaitingQuestBurst {
                    quest_id,
                    at_ms,
                    count,
                    last_ms,
                    ordinal_base: 0,
                    announced: false,
                    initial: is_initial_load,
                });
            }
        };
        for line in lines {
            let line_ms = crate::quest_lines::line_time_ms(line);
            if let Some(current) = line_ms {
                batch_last_ms = Some(current);
                // Rafale sans fin de combat dans le délai : hors combat.
                awaiting.retain(|burst| match burst.last_ms {
                    Some(last) if current - last > FIGHT_END_WINDOW_MS => {
                        resolved.push(ResolvedQuestBurst {
                            burst: burst.clone(),
                            fight: None,
                            played: Vec::new(),
                        });
                        false
                    }
                    _ => true,
                });
            }
            if let Some(achievement) = crate::quest_lines::parse_line(line) {
                last_quest = Some(achievement.quest_id);
                let this_ms = achievement.line_ms;
                let closed = self.quest_collector.push(achievement, now_ms);
                close(closed, open_last_ms, &mut awaiting);
                open_last_ms = this_ms;
            } else if crate::quest_lines::is_quest_success_message(line) {
                announced.extend(last_quest);
            } else if let Some((fight_id, end_ms)) = crate::quest_lines::parse_fight_end(line) {
                // La rafale ouverte se clôt ici : la même quête rendue juste après par l'autre
                // instance forme une autre rafale.
                close(self.quest_collector.flush(), open_last_ms, &mut awaiting);
                open_last_ms = None;
                let mut team = self.fight_characters.remove(&fight_id).unwrap_or_default();
                let mut kept = Vec::new();
                for mut burst in awaiting.drain(..) {
                    let follows = matches!(
                        (burst.last_ms, end_ms),
                        (Some(last), Some(end)) if (0..=FIGHT_END_WINDOW_MS).contains(&(end - last))
                    );
                    if !follows {
                        kept.push(burst);
                        continue;
                    }
                    // Deux équipes qui rendent la même quête au même instant peuvent ne former
                    // qu'une rafale : ce combat n'en prend que sa part, le reste attend sa fin.
                    if !team.is_empty() && (burst.count as usize) > team.len() {
                        let mut rest = burst.clone();
                        rest.count -= team.len() as u32;
                        rest.ordinal_base += team.len() as u32;
                        kept.push(rest);
                        burst.count = team.len() as u32;
                    }
                    resolved.push(ResolvedQuestBurst {
                        burst,
                        fight: Some(fight_id),
                        played: std::mem::take(&mut team),
                    });
                }
                awaiting = kept;
            }
        }
        close(self.quest_collector.flush(), open_last_ms, &mut awaiting);
        // Fin de lot : une rafale récente peut voir sa fin de combat au lot suivant.
        for mut burst in awaiting {
            let recent = matches!(
                (burst.last_ms, batch_last_ms),
                (Some(last), Some(end)) if end - last <= FIGHT_END_WINDOW_MS
            );
            // Aucun combat en cours : aucune fin de combat ne peut la rattacher.
            if !is_initial_load && recent && !self.fight_characters.is_empty() {
                // Une quête annoncée par le chat dans ce lot le reste au lot suivant.
                burst.announced |= announced.contains(&burst.quest_id);
                self.quest_carry.push(burst);
            } else {
                resolved.push(ResolvedQuestBurst {
                    burst,
                    fight: None,
                    played: Vec::new(),
                });
            }
        }
        if !self.quest_carry.is_empty() {
            self.quest_carry_since = now_ms;
        }
        self.finalize_quest_bursts(resolved, &announced);
    }

    /// Publie les rafales rattachées : historique et `pending_quest_bursts`.
    fn finalize_quest_bursts(
        &mut self,
        resolved: Vec<ResolvedQuestBurst>,
        announced: &std::collections::HashSet<i64>,
    ) {
        let index = crate::quests::QuestIndex::embedded();
        for ResolvedQuestBurst {
            burst,
            fight,
            played,
        } in resolved
        {
            let quest_id = burst.quest_id;
            let count = burst.count;
            // Succès caché ou interne (ex. 3713, débloqué en quittant un donjon) : absent du
            // référentiel et sans message « Vous avez réussi la quête » — ce n'est pas une quête.
            if index.get(quest_id).is_none() && !burst.announced && !announced.contains(&quest_id) {
                continue;
            }
            // Autant de personnages dans le combat que de lignes : ce sont eux. Sinon
            // l'historique garde la réussite sans nom ; l'interface la complète si le joueur
            // tranche.
            let names: Vec<Option<String>> = if fight.is_some() && played.len() == count as usize {
                played.iter().cloned().map(Some).collect()
            } else {
                vec![None; count as usize]
            };
            for (ordinal, character) in names.into_iter().enumerate() {
                self.pending_sync_events.push(crate::history::quest_event(
                    quest_id,
                    burst.at_ms,
                    burst.ordinal_base + ordinal as u32,
                    character,
                ));
            }
            self.pending_quest_bursts
                .push(crate::quest_lines::QuestBurst {
                    quest_id,
                    at_ms: burst.at_ms,
                    count,
                    fight,
                    played,
                    initial: burst.initial,
                });
        }
    }

    /// Committe le lot d'extraction de pacte en cours et ferme sa fenêtre — à une coupure du
    /// client (voir `is_client_cut_line`).
    fn flush_pact_window(&mut self, is_initial_load: bool) {
        let game_server = self.current_game_server();
        let ctx = ApplyContext {
            roster: self.roster.as_ref(),
            catalog: self.catalog.as_deref(),
            dungeons: self.dungeons.as_deref(),
            game_server: game_server.as_deref(),
            in_initial_sweep: is_initial_load,
        };
        let mut events = Vec::new();
        self.state.flush_pending_pact_batch(ctx, &mut events);
        self.pending_sync_events.extend(events);
    }

    /// Heure `HH:MM:SS,mmm` d'une ligne brute de `wakfu.log` (` INFO 22:40:59,637 [...] - ...`),
    /// `None` si la ligne n'en porte pas — même position que celle que le parser JS lit, pour
    /// que `ended_at_ms` d'un combat suspendu soit calé sur la même horloge que tout le reste.
    fn line_time(line: &str) -> Option<&str> {
        let time = line.split_whitespace().nth(1)?;
        let bytes = time.as_bytes();
        (bytes.len() == 12 && bytes[2] == b':' && bytes[5] == b':' && bytes[8] == b',')
            .then_some(time)
    }

    /// Applique UNE entrée du lot à l'état de session et aux compteurs — extrait de
    /// `ingest_batch` le 2026-09-13 pour pouvoir être appelé tronçon par tronçon (voir
    /// `is_client_cut_line`).
    fn apply_entry(
        &mut self,
        entry: &LogEntry,
        is_initial_load: bool,
        touched_fight_ids: &mut std::collections::HashSet<i64>,
    ) {
        if let Some(fight_id) = entry_fight_id(entry) {
            touched_fight_ids.insert(fight_id);
        }
        self.notice_character(entry);
        let game_server = self.current_game_server();
        // Construit `ctx` en accédant directement aux champs de `self` (pas via une méthode
        // `&self`) : le vérificateur d'emprunts ne sait raisonner sur des champs disjoints
        // (`roster`/`catalog`/`dungeons`, immuables) qu'à ce niveau — masqués derrière un
        // appel de méthode, ils entreraient en conflit avec l'emprunt mutable de `self.state`
        // juste en dessous.
        let ctx = ApplyContext {
            roster: self.roster.as_ref(),
            catalog: self.catalog.as_deref(),
            dungeons: self.dungeons.as_deref(),
            game_server: game_server.as_deref(),
            in_initial_sweep: is_initial_load,
        };
        let mut new_sync_events = Vec::new();
        let implicitly_defeated = self.state.apply(entry, ctx, &mut new_sync_events);
        self.pending_sync_events.extend(new_sync_events);
        // Miroir du gating `currentBatchIsInitialLoad` de `registerLoot`/`registerDefeat` côté
        // web (voir `watchlist.rs`) : le contenu déjà présent dans le fichier au premier
        // chargement ne doit pas regonfler un compteur qui persiste d'une session à l'autre.
        // Retrait d'un objet mis en vente par le joueur (voir `track_hdv_retrievals`) : la
        // watchlist ne le voit pas, sauf si l'option le demande.
        let skip_watchlist = self.state.last_loot_was_hdv_retrieval && !self.track_hdv_retrievals;
        if !is_initial_load {
            if skip_watchlist {
                tracing::debug!(time = entry.time(), "retrait HDV ignoré par le suivi");
            } else {
                self.pending_alerts.extend(self.watchlist.apply(entry));
            }
            // Filet de rattrapage du dernier ennemi d'un combat (voir la doc de
            // `SessionState::apply`, cas `CombatEnd`) : crédité à la watchlist comme s'il
            // s'agissait d'autant de `LogEntry::EnemyDefeated` supplémentaires — même chemin,
            // pas de logique dupliquée dans `WatchlistState`.
            for name in implicitly_defeated {
                let alerts = self.watchlist.apply(&LogEntry::EnemyDefeated {
                    time: entry.time().to_string(),
                    name,
                    fight_id: None,
                });
                self.pending_alerts.extend(alerts);
            }
            // Miroir de `registerLoot` (`stats-store.service.ts`), même gating
            // `currentBatchIsInitialLoad` que ci-dessus — indépendant de la watchlist (voir la
            // doc de `profile.rs`) : déclenché pour TOUT ramassage dont le nom est dans la liste
            // d'alertes du compte, suivi ou non, **son activé ou non** — écart voulu avec le
            // web, qui ignore une entrée silencieuse (voir `profile::LootAlert`) : ici l'entrée
            // silencieuse garde sa carte et ses confettis, seul le son se tait.
            if let LogEntry::Loot { item, quantity, .. } = entry {
                if let Some(sound_entry) = crate::profile::find_sound_item(&self.sound_items, item)
                {
                    self.pending_loot_alerts.push(crate::profile::LootAlert {
                        name: item.clone(),
                        quantity: *quantity,
                        catalog_id: sound_entry.catalog_id,
                        sound_enabled: sound_entry.enabled,
                    });
                }
            }
            // Miroir de l'`effect` d'alerte de `ChatPanelComponent` (web), même gating
            // `wasLastBatchInitialLoad` : un message déjà dans le fichier à l'ouverture a déjà
            // été vu, il ne sonne pas. Indépendant de tout panneau — le jeu affiche déjà son
            // chat, l'overlay ne fait que prévenir (voir `chat_alert.rs`).
            if let LogEntry::Chat {
                channel,
                author,
                message,
                ..
            } = entry
            {
                if let Some(filter) = crate::chat_alert::matching_filter(
                    &self.chat_filters,
                    *channel,
                    author,
                    message,
                ) {
                    self.pending_chat_alerts.push(crate::chat_alert::ChatAlert {
                        channel: *channel,
                        author: author.clone(),
                        message: message.clone(),
                        filter: filter.clone(),
                    });
                }
            }
        }
    }

    pub fn snapshot(&self) -> SessionSnapshot {
        self.state.snapshot()
    }
}

/// `fight_id` porté par un `LogEntry`, quand la variante en a un — miroir du besoin de
/// `Engine::ingest_batch` pour savoir quels combats persister/supprimer sur disque après un lot
/// (voir `fight_store.rs`). Volontairement séparé de `LogEntry::time()` (déjà exhaustif pour un
/// besoin différent) : toutes les variantes n'ont pas de `fight_id`, `None` ici couvre à la fois
/// « pas de notion de combat » (chat, échange...) et « combat non résolu par le parser ».
fn entry_fight_id(entry: &LogEntry) -> Option<i64> {
    match entry {
        LogEntry::FighterJoined { fight_id, .. } | LogEntry::CombatEnd { fight_id, .. } => {
            Some(*fight_id)
        }
        LogEntry::KamaGain { fight_id, .. }
        | LogEntry::XpGain { fight_id, .. }
        | LogEntry::SpellCast { fight_id, .. }
        | LogEntry::Damage { fight_id, .. }
        | LogEntry::Heal { fight_id, .. }
        | LogEntry::Armor { fight_id, .. }
        | LogEntry::EnemyDefeated { fight_id, .. }
        | LogEntry::EnemyFled { fight_id, .. }
        | LogEntry::CombatDefeatMarker { fight_id, .. }
        | LogEntry::TurnEnded { fight_id, .. }
        | LogEntry::Loot { fight_id, .. }
        | LogEntry::ChallengeResult { fight_id, .. } => *fight_id,
        LogEntry::Chat { .. }
        | LogEntry::KamaLoss { .. }
        | LogEntry::CombatStart { .. }
        | LogEntry::MarketOccupation { .. }
        | LogEntry::ItemLoss { .. }
        | LogEntry::ClientLifecycle { .. }
        | LogEntry::InteractiveWalkon { .. }
        | LogEntry::LogDateAnchor { .. }
        | LogEntry::TradeCompleted { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un `fighter_id` neuf à chaque appel, comme chaque combattant réel en a un : deux
    /// homonymes construits ici sont deux combattants distincts (voir
    /// `FightWorking::fighter_ids_seen`). La réémission d'une jointure se construit avec
    /// `fighter_rejoined`.
    fn fighter_joined(
        fight_id: i64,
        name: &str,
        breed: i64,
        is_controlled_by_ai: bool,
    ) -> LogEntry {
        use std::sync::atomic::{AtomicI64, Ordering};
        static NEXT_ID: AtomicI64 = AtomicI64::new(1);
        fighter_rejoined(
            fight_id,
            name,
            breed,
            NEXT_ID.fetch_add(1, Ordering::Relaxed),
            is_controlled_by_ai,
        )
    }

    /// Jointure d'un combattant au `fighter_id` donné — une réémission quand cet identifiant a
    /// déjà rejoint ce combat.
    fn fighter_rejoined(
        fight_id: i64,
        name: &str,
        breed: i64,
        fighter_id: i64,
        is_controlled_by_ai: bool,
    ) -> LogEntry {
        LogEntry::FighterJoined {
            time: "12:00:00,000".to_string(),
            fight_id,
            name: name.to_string(),
            breed,
            fighter_id,
            is_controlled_by_ai,
            summoned_by: None,
        }
    }

    /// Retour utilisateur du 2026-09-14 (capture à l'appui, combat à six personnages sur deux
    /// clients) : chaque client réécrit `[_FL_] … join the fight` pour les mêmes combattants,
    /// et l'un d'eux figurait deux fois au panneau Combat avec ses dégâts répartis — la ligne
    /// fantôme créée par la réémission passait pour un homonyme à la file d'initiative, qui lui
    /// donnait le deuxième tour. Un `fighter_id` déjà vu ne crée pas de ligne.
    #[test]
    fn une_jointure_reemise_ne_cree_pas_de_deuxieme_ligne() {
        let mut state = SessionState::default();
        let ctx = ApplyContext::default();
        state.apply(
            &fighter_rejoined(1, "Sagittarius Caecus", 9, 5749864, false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &fighter_rejoined(1, "Oumbra", 4, 90000007, false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &fighter_rejoined(1, "Sagittarius Caecus", 9, 5749864, false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &fighter_rejoined(1, "Oumbra", 4, 90000007, false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &fighter_joined(1, "Sac à patates", 2335, true),
            ctx,
            &mut Vec::new(),
        );
        // Tour 1.
        state.apply(&spell_cast(1, "Sagittarius Caecus"), ctx, &mut Vec::new());
        state.apply(&damage(1, "Sagittarius Caecus", 100), ctx, &mut Vec::new());
        state.apply(&spell_cast(1, "Oumbra"), ctx, &mut Vec::new());
        state.apply(&damage(1, "Oumbra", 50), ctx, &mut Vec::new());
        state.apply(&turn_ended(1), ctx, &mut Vec::new());
        // Tour 2 : les dégâts restent sur la même ligne.
        state.apply(&spell_cast(1, "Sagittarius Caecus"), ctx, &mut Vec::new());
        state.apply(&damage(1, "Sagittarius Caecus", 70), ctx, &mut Vec::new());

        let fight = &state.snapshot().fights[0];
        let names: Vec<&str> = fight.fighters.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["Sagittarius Caecus", "Oumbra", "Sac à patates"]);
        assert_eq!(fight.fighters[0].total_damage, 170);
    }

    /// Comme `fighter_joined`, mais pour une invocation (`summoned_by` renseigné) — `wakfu.log`
    /// logue TOUJOURS `is_controlled_by_ai: true` pour une invocation, même alliée, d'où le
    /// paramètre fixé en dur ici plutôt qu'exposé à l'appelant (jamais autre chose en pratique).
    fn summoned_fighter_joined(fight_id: i64, name: &str, summoned_by: &str) -> LogEntry {
        LogEntry::FighterJoined {
            time: "12:00:00,000".to_string(),
            fight_id,
            name: name.to_string(),
            breed: 0,
            fighter_id: 2,
            is_controlled_by_ai: true,
            summoned_by: Some(summoned_by.to_string()),
        }
    }

    fn damage(fight_id: i64, attacker: &str, amount: i64) -> LogEntry {
        LogEntry::Damage {
            time: "12:00:01,000".to_string(),
            target: "cible".to_string(),
            attacker: attacker.to_string(),
            spell: "sort".to_string(),
            element: crate::model::DamageElement::Neutre,
            amount,
            fight_id: Some(fight_id),
        }
    }

    fn spell_cast(fight_id: i64, caster: &str) -> LogEntry {
        spell_cast_named(fight_id, caster, "sort", false)
    }

    fn turn_ended(fight_id: i64) -> LogEntry {
        LogEntry::TurnEnded {
            time: "12:00:00,700".to_string(),
            carried_seconds: 12,
            fight_id: Some(fight_id),
        }
    }

    fn spell_cast_named(fight_id: i64, caster: &str, spell: &str, critical: bool) -> LogEntry {
        LogEntry::SpellCast {
            time: "12:00:00,500".to_string(),
            caster: caster.to_string(),
            spell: spell.to_string(),
            critical,
            fight_id: Some(fight_id),
        }
    }

    fn cast_names(state: &SessionState, fight_id: i64, name: &str) -> Vec<(String, bool)> {
        state.fights[&fight_id]
            .snapshot
            .fighters
            .iter()
            .find(|f| f.name == name)
            .expect("combattant connu")
            .last_turn_casts
            .iter()
            .map(|c| (c.spell.clone(), c.critical))
            .collect()
    }

    /// Bloc « ligne de sorts » (voir `FighterDamage::last_turn_casts`) : les sorts d'un allié
    /// s'accumulent dans l'ordre du log tant que son tour dure, critique compris, et
    /// `FightSnapshot::last_ally_caster` pointe vers lui.
    #[test]
    fn spell_cast_d_un_allie_alimente_les_sorts_du_tour_et_le_dernier_lanceur() {
        let mut state = SessionState::default();
        let ctx = ApplyContext::default();
        state.apply(&fighter_joined(1, "Bwork", 1, true), ctx, &mut Vec::new());
        state.apply(
            &fighter_joined(1, "Oumbra", 15, false),
            ctx,
            &mut Vec::new(),
        );

        state.apply(
            &spell_cast_named(1, "Oumbra", "Chasseur", false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &spell_cast_named(1, "Oumbra", "Croc-en-jambe", true),
            ctx,
            &mut Vec::new(),
        );

        assert_eq!(
            cast_names(&state, 1, "Oumbra"),
            vec![
                ("Chasseur".to_string(), false),
                ("Croc-en-jambe".to_string(), true)
            ]
        );
        let fight = &state.fights[&1].snapshot;
        assert_eq!(
            fight.last_ally_caster,
            Some(1),
            "index d'Oumbra dans `fighters`"
        );
        assert_eq!(fight.fighters[1].last_turn, 1);
    }

    /// Décision utilisateur : aucun historique au-delà du tour courant — quand l'allié rejoue
    /// après qu'un autre acteur a joué, sa liste repart de zéro avec ce premier sort en n° 1.
    #[test]
    fn nouveau_tour_de_l_allie_remet_ses_sorts_a_zero() {
        let mut state = SessionState::default();
        let ctx = ApplyContext::default();
        state.apply(
            &fighter_joined(1, "Oumbra", 15, false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(&fighter_joined(1, "Bwork", 1, true), ctx, &mut Vec::new());

        state.apply(
            &spell_cast_named(1, "Oumbra", "Chasseur", false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &spell_cast_named(1, "Oumbra", "Proie", false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &spell_cast_named(1, "Bwork", "Coup d'Koko", false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &spell_cast_named(1, "Oumbra", "Canine", false),
            ctx,
            &mut Vec::new(),
        );

        assert_eq!(
            cast_names(&state, 1, "Oumbra"),
            vec![("Canine".to_string(), false)]
        );
        assert_eq!(state.fights[&1].snapshot.fighters[0].last_turn, 2);
    }

    /// Vue Ennemis (13 sept. 2026) : un lanceur ennemi alimente SES sorts du tour et
    /// `last_enemy_caster`, sans jamais toucher à `last_ally_caster` (qui garde le dernier ALLIÉ,
    /// même si un ennemi a joué depuis) — et réciproquement.
    #[test]
    fn spell_cast_ennemi_alimente_ses_sorts_et_le_dernier_lanceur_ennemi_seulement() {
        let mut state = SessionState::default();
        let ctx = ApplyContext::default();
        state.apply(
            &fighter_joined(1, "Oumbra", 15, false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(&fighter_joined(1, "Bwork", 1, true), ctx, &mut Vec::new());

        state.apply(
            &spell_cast_named(1, "Oumbra", "Chasseur", false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &spell_cast_named(1, "Bwork", "Coup d'Koko", true),
            ctx,
            &mut Vec::new(),
        );

        assert_eq!(
            cast_names(&state, 1, "Bwork"),
            vec![("Coup d'Koko".to_string(), true)]
        );
        let fight = &state.fights[&1].snapshot;
        assert_eq!(fight.fighters[1].last_turn, 1);
        assert_eq!(
            fight.last_ally_caster,
            Some(0),
            "inchangé par le lanceur ennemi"
        );
        assert_eq!(fight.last_enemy_caster, Some(1));
        assert_eq!(
            fight.fighters[1].breed,
            Some(1),
            "breed brut de la jointure"
        );
    }

    /// Deux instances homonymes qui jouent chacune leur tour, séparées par un autre acteur, sont
    /// deux lignes distinctes avec chacune ses sorts — le siège d'initiative les distingue comme
    /// il le fait déjà pour les dégâts.
    #[test]
    fn deux_homonymes_separes_par_un_autre_acteur_ont_chacun_leurs_sorts() {
        let mut state = SessionState::default();
        let ctx = ApplyContext::default();
        state.apply(
            &fighter_joined(1, "Grokoko", 4728, true),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &fighter_joined(1, "Grokoko", 4728, true),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &fighter_joined(1, "Oumbra", 15, false),
            ctx,
            &mut Vec::new(),
        );

        state.apply(
            &spell_cast_named(1, "Grokoko", "Coup d'Koko", false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &spell_cast_named(1, "Oumbra", "Chasseur", false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &spell_cast_named(1, "Grokoko", "Kokolatte", false),
            ctx,
            &mut Vec::new(),
        );

        let fight = &state.fights[&1].snapshot;
        let casts = |idx: usize| -> Vec<&str> {
            fight.fighters[idx]
                .last_turn_casts
                .iter()
                .map(|c| c.spell.as_str())
                .collect()
        };
        assert_eq!(casts(0), vec!["Coup d'Koko"]);
        assert_eq!(casts(1), vec!["Kokolatte"]);
        assert_eq!(fight.last_enemy_caster, Some(1));
    }

    /// Limite héritée de `register_fight_turn` (voir la doc de `FighterDamage::last_turn_casts`) :
    /// deux homonymes qui jouent l'un APRÈS l'autre sans autre acteur entre eux sont fusionnés sur
    /// un seul siège — les sorts du second s'ajoutent à la liste du premier, le second reste vide.
    /// Figé ici pour que le comportement soit connu, pas découvert en capture.
    #[test]
    fn deux_homonymes_consecutifs_sont_fusionnes_sur_un_siege() {
        let mut state = SessionState::default();
        let ctx = ApplyContext::default();
        state.apply(
            &fighter_joined(1, "Grokoko", 4728, true),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &fighter_joined(1, "Grokoko", 4728, true),
            ctx,
            &mut Vec::new(),
        );

        state.apply(
            &spell_cast_named(1, "Grokoko", "Coup d'Koko", false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &spell_cast_named(1, "Grokoko", "Kokolatte", false),
            ctx,
            &mut Vec::new(),
        );

        let fight = &state.fights[&1].snapshot;
        assert_eq!(fight.fighters[0].last_turn_casts.len(), 2);
        assert!(fight.fighters[1].last_turn_casts.is_empty());
        assert_eq!(fight.last_enemy_caster, Some(0));
    }

    /// Frontière de tour (voir `FightWorking::end_own_turn`) : un tour allié passé sans sort ne
    /// laisse aucune ligne, sauf la fin de tour du personnage du joueur — elle suffit à attribuer
    /// le second « Grokoko » à l'autre instance, là où le test précédent les fusionne.
    #[test]
    fn deux_homonymes_separes_par_une_fin_de_tour_alliee_ont_chacun_leurs_sorts() {
        let mut state = SessionState::default();
        let ctx = ApplyContext::default();
        state.apply(
            &fighter_joined(1, "Grokoko", 4728, true),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &fighter_joined(1, "Oumbra", 15, false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &fighter_joined(1, "Grokoko", 4728, true),
            ctx,
            &mut Vec::new(),
        );

        state.apply(
            &spell_cast_named(1, "Grokoko", "Coup d'Koko", false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(&turn_ended(1), ctx, &mut Vec::new()); // Oumbra a passé son tour sans sort
        state.apply(
            &spell_cast_named(1, "Grokoko", "Kokolatte", false),
            ctx,
            &mut Vec::new(),
        );

        let fight = &state.fights[&1].snapshot;
        let casts = |idx: usize| -> Vec<&str> {
            fight.fighters[idx]
                .last_turn_casts
                .iter()
                .map(|c| c.spell.as_str())
                .collect()
        };
        assert_eq!(casts(0), vec!["Coup d'Koko"]);
        assert_eq!(casts(2), vec!["Kokolatte"]);
        assert_eq!(fight.last_enemy_caster, Some(2));
    }

    /// Un seul Grokoko : après une fin de tour alliée, son sort suivant ouvre un NOUVEAU tour (la
    /// file a bouclé), la liste repart de zéro — jamais un second siège fantôme.
    #[test]
    fn un_homonyme_unique_apres_une_fin_de_tour_alliee_rejoue_un_nouveau_tour() {
        let mut state = SessionState::default();
        let ctx = ApplyContext::default();
        state.apply(
            &fighter_joined(1, "Grokoko", 4728, true),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &fighter_joined(1, "Oumbra", 15, false),
            ctx,
            &mut Vec::new(),
        );

        state.apply(
            &spell_cast_named(1, "Grokoko", "Coup d'Koko", false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(&turn_ended(1), ctx, &mut Vec::new());
        state.apply(
            &spell_cast_named(1, "Grokoko", "Kokolatte", false),
            ctx,
            &mut Vec::new(),
        );

        let fight = &state.fights[&1].snapshot;
        assert_eq!(fight.fighters.len(), 2);
        assert_eq!(
            fight.fighters[0]
                .last_turn_casts
                .iter()
                .map(|c| c.spell.as_str())
                .collect::<Vec<_>>(),
            vec!["Kokolatte"]
        );
        assert_eq!(fight.fighters[0].last_turn, 2);
    }

    /// Un lanceur inconnu du combat (invocation jamais ajoutée à `fighters`, jointure manquée) ne
    /// doit créditer AUCUN combattant — le repli « index 0 » de `resolve_next_actor` est réservé à
    /// l'attribution des dégâts (voir `register_fight_turn`).
    #[test]
    fn spell_cast_d_un_lanceur_inconnu_ne_credite_personne() {
        let mut state = SessionState::default();
        let ctx = ApplyContext::default();
        state.apply(
            &fighter_joined(1, "Oumbra", 15, false),
            ctx,
            &mut Vec::new(),
        );

        state.apply(
            &spell_cast_named(1, "Totem", "Aura", false),
            ctx,
            &mut Vec::new(),
        );

        assert!(cast_names(&state, 1, "Oumbra").is_empty());
        assert_eq!(state.fights[&1].snapshot.last_ally_caster, None);
    }

    /// Une ligne de dégâts dont l'attaquant n'a jamais rejoint CE combat ne crée aucune ligne —
    /// ni « Inconnu » (attaquant irrésolu par le parser), ni un combattant d'un autre combat
    /// concurrent mal routé (2026-09-23, voir `fighter_mut`).
    #[test]
    fn degats_d_un_attaquant_inconnu_du_combat_ne_creent_aucune_ligne() {
        let mut state = SessionState::default();
        let ctx = ApplyContext::default();
        state.apply(
            &fighter_joined(1, "Oumbra", 15, false),
            ctx,
            &mut Vec::new(),
        );

        state.apply(&damage(1, "Inconnu", 5_649), ctx, &mut Vec::new());
        state.apply(&damage(1, "Canis Furiosus", 7_194), ctx, &mut Vec::new());

        let fight = &state.fights[&1].snapshot;
        assert_eq!(fight.fighters.len(), 1, "{:?}", fight.fighters);
        assert_eq!(fight.fighters[0].name, "Oumbra");
        assert_eq!(fight.fighters[0].total_damage, 0);
    }

    #[test]
    fn les_sorts_du_tour_sont_bornes() {
        let mut state = SessionState::default();
        let ctx = ApplyContext::default();
        state.apply(
            &fighter_joined(1, "Oumbra", 15, false),
            ctx,
            &mut Vec::new(),
        );
        for i in 0..(MAX_LAST_TURN_CASTS + 5) {
            state.apply(
                &spell_cast_named(1, "Oumbra", &format!("Sort {i}"), false),
                ctx,
                &mut Vec::new(),
            );
        }
        assert_eq!(cast_names(&state, 1, "Oumbra").len(), MAX_LAST_TURN_CASTS);
    }

    /// Les champs du bloc « ligne de sorts » (`last_turn_casts`, `last_turn`, `breed`,
    /// `last_ally_caster`, `last_enemy_caster`) voyagent avec `fight_store` (round-trip JSON), et
    /// un fichier antérieur sans eux reste lisible (`#[serde(default)]`).
    #[test]
    fn sorts_du_tour_serialises_et_replis_par_defaut() {
        let mut state = SessionState::default();
        let ctx = ApplyContext::default();
        state.apply(
            &fighter_joined(1, "Oumbra", 15, false),
            ctx,
            &mut Vec::new(),
        );
        state.apply(
            &spell_cast_named(1, "Oumbra", "Chasseur", true),
            ctx,
            &mut Vec::new(),
        );
        let snapshot = &state.fights[&1].snapshot;
        let json = serde_json::to_string(snapshot).unwrap();
        let back: FightSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(&back, snapshot);

        let legacy: FightSnapshot = serde_json::from_str(
            r#"{"fight_id":1,"ongoing":true,"result":null,"fighters":[{"name":"Oumbra","is_ally":true,"total_damage":0,"total_heal":0,"class_name":null,"gender":"m"}]}"#,
        )
        .unwrap();
        assert!(legacy.fighters[0].last_turn_casts.is_empty());
        assert_eq!(legacy.fighters[0].last_turn, 0);
        assert_eq!(
            legacy.fighters[0].breed, None,
            "combat d'avant le champ `breed`"
        );
        assert_eq!(legacy.last_ally_caster, None);
        assert_eq!(legacy.last_enemy_caster, None);
    }

    fn roster_with(name: &str, class_name: &str, gender: Gender) -> RosterIndex {
        RosterIndex::from_settings_json(&serde_json::json!({
            "roster": [{
                "characters": [{ "name": name, "className": class_name, "gender": if gender == Gender::F { "f" } else { "m" } }],
            }],
        }))
    }

    #[test]
    fn roster_prioritaire_sur_breed_pour_un_allie_confirme() {
        let mut state = SessionState::default();
        let roster = roster_with("Oumbra", "cra", Gender::F);
        // breed=1 (feca) volontairement en désaccord avec le roster (iop) : le roster doit gagner.
        state.apply(
            &fighter_joined(1, "Oumbra", 1, false),
            ApplyContext {
                roster: Some(&roster),
                ..Default::default()
            },
            &mut Vec::new(),
        );

        let fighter = &state.fights[&1].snapshot.fighters[0];
        assert_eq!(fighter.class_name.as_deref(), Some("cra"));
        assert_eq!(fighter.gender, Gender::F);
    }

    #[test]
    fn repli_sur_breed_si_absent_du_roster() {
        let mut state = SessionState::default();
        let roster = roster_with("QuelquUnDAutre", "sram", Gender::F);
        state.apply(
            &fighter_joined(1, "Oumbra", 8, false),
            ApplyContext {
                roster: Some(&roster),
                ..Default::default()
            },
            &mut Vec::new(),
        ); // breed 8 = iop

        let fighter = &state.fights[&1].snapshot.fighters[0];
        assert_eq!(fighter.class_name.as_deref(), Some("iop"));
        assert_eq!(fighter.gender, Gender::M); // repli par défaut, pas d'info de sexe via breed
    }

    #[test]
    fn aucune_classe_sans_roster_ni_breed_connu() {
        let mut state = SessionState::default();
        state.apply(
            &fighter_joined(1, "Oumbra", 0, false),
            ApplyContext::default(),
            &mut Vec::new(),
        ); // breed 0 : inconnu

        let fighter = &state.fights[&1].snapshot.fighters[0];
        assert_eq!(fighter.class_name, None);
    }

    #[test]
    fn un_ennemi_na_jamais_de_classe_meme_avec_un_breed_valide() {
        let mut state = SessionState::default();
        let roster = roster_with("Monstre", "iop", Gender::M); // ne doit jamais s'appliquer
        state.apply(
            &fighter_joined(1, "Monstre", 1, true),
            ApplyContext {
                roster: Some(&roster),
                ..Default::default()
            },
            &mut Vec::new(),
        ); // breed 1 = feca, is_controlled_by_ai=true

        let fighter = &state.fights[&1].snapshot.fighters[0];
        assert!(!fighter.is_ally);
        assert_eq!(fighter.class_name, None);
    }

    /// Cas multi-compte réel (2026-09-01) : `wakfu.log` entrelace les lignes de deux personnages
    /// en combat simultané — deux `fight_id` distincts ne doivent JAMAIS s'écraser l'un l'autre.
    #[test]
    fn deux_combats_simultanes_entrelaces_restent_independants() {
        let mut state = SessionState::default();
        // Entrelacement délibéré : A rejoint, B rejoint, dégâts A, dégâts B, dégâts A...
        state.apply(
            &fighter_joined(1, "PersoA", 9, false),
            ApplyContext::default(),
            &mut Vec::new(),
        ); // fight 1, cra
        state.apply(
            &fighter_joined(2, "PersoB", 4, false),
            ApplyContext::default(),
            &mut Vec::new(),
        ); // fight 2, sram
        state.apply(
            &damage(1, "PersoA", 100),
            ApplyContext::default(),
            &mut Vec::new(),
        );
        state.apply(
            &damage(2, "PersoB", 50),
            ApplyContext::default(),
            &mut Vec::new(),
        );
        state.apply(
            &damage(1, "PersoA", 25),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        let snapshot = state.snapshot();
        assert_eq!(snapshot.fights.len(), 2);
        let fight1 = snapshot.fights.iter().find(|f| f.fight_id == 1).unwrap();
        let fight2 = snapshot.fights.iter().find(|f| f.fight_id == 2).unwrap();
        assert_eq!(fight1.fighters[0].total_damage, 125);
        assert_eq!(fight2.fighters[0].total_damage, 50);
    }

    /// Régression réelle (retour utilisateur, 2026-09-02, captures d'écran à l'appui) :
    /// « il n'y a que quatre monstres qui sont toujours affichés, pas plus » sur des combats qui
    /// en affichent visiblement bien plus — deux ennemis EXACTEMENT homonymes (pack du même
    /// monstre) se fusionnaient en une seule ligne. Séquence délibérément entrelacée pour exercer
    /// la file d'initiative (`InitiativeSeat`/`resolve_next_actor`) : un sort d'un tiers ("Oumbra")
    /// s'intercale entre les deux tours de "Mouton", condition nécessaire pour que le deuxième
    /// tour soit reconnu comme une AUTRE instance plutôt que fusionné avec le premier (limite
    /// documentée, voir la doc de `resolve_next_actor`).
    #[test]
    fn deux_ennemis_homonymes_dans_un_meme_combat_restent_deux_lignes_distinctes() {
        let mut state = SessionState::default();
        state.apply(
            &fighter_joined(1, "Mouton", 1, true),
            ApplyContext::default(),
            &mut Vec::new(),
        ); // 1ʳᵉ instance
        state.apply(
            &fighter_joined(1, "Mouton", 1, true),
            ApplyContext::default(),
            &mut Vec::new(),
        ); // 2ᵉ instance, MÊME nom
        state.apply(
            &fighter_joined(1, "Oumbra", 9, false),
            ApplyContext::default(),
            &mut Vec::new(),
        ); // allié, sert d'intercalaire

        state.apply(
            &spell_cast(1, "Mouton"),
            ApplyContext::default(),
            &mut Vec::new(),
        ); // 1er tour de Mouton -> siège #1
        state.apply(
            &damage(1, "Mouton", 50),
            ApplyContext::default(),
            &mut Vec::new(),
        );
        state.apply(
            &spell_cast(1, "Oumbra"),
            ApplyContext::default(),
            &mut Vec::new(),
        ); // tour intercalaire (autre acteur)
        state.apply(
            &spell_cast(1, "Mouton"),
            ApplyContext::default(),
            &mut Vec::new(),
        ); // tour SUIVANT de Mouton -> siège #2
        state.apply(
            &damage(1, "Mouton", 30),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        let snapshot = state.snapshot();
        let fight = &snapshot.fights[0];
        let moutons: Vec<i64> = fight
            .fighters
            .iter()
            .filter(|f| f.name == "Mouton")
            .map(|f| f.total_damage)
            .collect();

        assert_eq!(
            fight.fighters.len(),
            3,
            "3 combattants distincts ont rejoint (2 Mouton + 1 Oumbra), aucune fusion attendue"
        );
        assert_eq!(
            moutons,
            vec![50, 30],
            "chaque tour de Mouton doit créditer une instance DIFFÉRENTE, pas toujours la même"
        );
    }

    /// Retour utilisateur 2026-09-02 (captures d'écran à l'appui) : l'invocation d'un allié
    /// (mécanisme, totem) s'affichait à tort côté ennemis — `wakfu.log` logue TOUJOURS
    /// `is_controlled_by_ai: true` pour une invocation, quel que soit le camp réel de son
    /// invocateur. `summoned_by` doit donc primer sur `is_controlled_by_ai` : aucune ligne pour
    /// l'invocation, ni alliée ni ennemie (voir la doc de module).
    #[test]
    fn une_invocation_nobtient_jamais_sa_propre_ligne() {
        let mut state = SessionState::default();
        state.apply(
            &fighter_joined(1, "Oumbra", 9, false),
            ApplyContext::default(),
            &mut Vec::new(),
        ); // allié invocateur
        state.apply(
            &summoned_fighter_joined(1, "Balise de Contact", "Oumbra"),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        let fight = &state.fights[&1];
        assert_eq!(
            fight.snapshot.fighters.len(),
            1,
            "seul l'invocateur doit avoir une ligne, jamais son invocation"
        );
        assert_eq!(fight.snapshot.fighters[0].name, "Oumbra");
    }

    /// Complète le test ci-dessus : si une ligne de dégâts porte malgré tout le nom BRUT de
    /// l'invocation (cas non réattribué par le parser, voir `fighter_mut`), ces dégâts ne doivent
    /// créditer PERSONNE — ni l'invocation (pas de ligne), ni l'invocateur par erreur (miroir du
    /// filtre `summonNames` d'`addDamage`/`ensurePresent` côté web).
    #[test]
    fn les_degats_bruts_dune_invocation_ne_creditent_personne() {
        let mut state = SessionState::default();
        state.apply(
            &fighter_joined(1, "Oumbra", 9, false),
            ApplyContext::default(),
            &mut Vec::new(),
        );
        state.apply(
            &summoned_fighter_joined(1, "Balise de Contact", "Oumbra"),
            ApplyContext::default(),
            &mut Vec::new(),
        );
        state.apply(
            &damage(1, "Balise de Contact", 999),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        let fight = &state.fights[&1];
        assert_eq!(fight.snapshot.fighters.len(), 1);
        assert_eq!(
            fight.snapshot.fighters[0].total_damage, 0,
            "les dégâts d'une invocation non réattribuée ne doivent créditer personne"
        );
    }

    #[test]
    fn fight_for_character_retrouve_le_bon_combat_par_personnage() {
        let mut state = SessionState::default();
        state.apply(
            &fighter_joined(1, "Zoroark Shiny", 9, false),
            ApplyContext::default(),
            &mut Vec::new(),
        );
        state.apply(
            &fighter_joined(2, "Canis Furiosus", 4, false),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        let snapshot = state.snapshot();
        assert_eq!(
            snapshot
                .fight_for_character("Zoroark Shiny")
                .map(|f| f.fight_id),
            Some(1)
        );
        assert_eq!(
            snapshot
                .fight_for_character("Canis Furiosus")
                .map(|f| f.fight_id),
            Some(2)
        );
        // Insensible casse/accents, comme le roster.
        assert_eq!(
            snapshot
                .fight_for_character("zoroark shiny")
                .map(|f| f.fight_id),
            Some(1)
        );
    }

    #[test]
    fn fight_for_character_absent_renvoie_none() {
        let mut state = SessionState::default();
        state.apply(
            &fighter_joined(1, "Zoroark Shiny", 9, false),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        let snapshot = state.snapshot();
        assert_eq!(snapshot.fight_for_character("Personne Ici"), None);
    }

    #[test]
    fn purge_ne_touche_jamais_un_combat_en_cours() {
        let mut state = SessionState::default();
        // MAX_TRACKED_FIGHTS + quelques combats, tous terminés sauf le tout premier (`ongoing`).
        state.apply(
            &fighter_joined(0, "EnCours", 9, false),
            ApplyContext::default(),
            &mut Vec::new(),
        );
        for fight_id in 1..=(MAX_TRACKED_FIGHTS as i64 + 5) {
            state.apply(
                &fighter_joined(fight_id, "Autre", 9, false),
                ApplyContext::default(),
                &mut Vec::new(),
            );
            state.apply(
                &LogEntry::CombatEnd {
                    time: "12:00:02,000".to_string(),
                    fight_id,
                    result: FightResult::Won,
                },
                ApplyContext::default(),
                &mut Vec::new(),
            );
        }

        assert!(state.fights.len() <= MAX_TRACKED_FIGHTS);
        assert!(
            state.fights.contains_key(&0),
            "le combat encore en cours ne doit jamais être purgé"
        );
        assert!(state.fights[&0].snapshot.ongoing);
    }

    fn combat_end(fight_id: i64, result: FightResult) -> LogEntry {
        LogEntry::CombatEnd {
            time: "12:00:02,000".to_string(),
            fight_id,
            result,
        }
    }

    fn enemy_defeated(fight_id: i64, name: &str) -> LogEntry {
        LogEntry::EnemyDefeated {
            time: "12:00:01,500".to_string(),
            name: name.to_string(),
            fight_id: Some(fight_id),
        }
    }

    fn enemy_fled(fight_id: i64, name: &str) -> LogEntry {
        LogEntry::EnemyFled {
            time: "12:00:01,500".to_string(),
            name: name.to_string(),
            fight_id: Some(fight_id),
        }
    }

    /// Régression réelle (retour utilisateur, 2026-09-01) : un boss qui meurt exactement en même
    /// temps que la fin du combat n'a pas toujours droit à sa propre ligne "est KO !" — voir la
    /// doc de `SessionState::apply`, cas `CombatEnd`.
    #[test]
    fn filet_de_rattrapage_credite_un_ennemi_jamais_vaincu_explicitement_sur_victoire() {
        let mut state = SessionState::default();
        state.apply(
            &fighter_joined(1, "El Pochito", 1, true),
            ApplyContext::default(),
            &mut Vec::new(),
        );
        state.apply(
            &fighter_joined(1, "Oumbra Canin", 15, false),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        let implicitly_defeated = state.apply(
            &combat_end(1, FightResult::Won),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        assert_eq!(implicitly_defeated, vec!["El Pochito".to_string()]);
    }

    #[test]
    fn filet_de_rattrapage_ne_double_compte_pas_un_ennemi_deja_vaincu_explicitement() {
        let mut state = SessionState::default();
        state.apply(
            &fighter_joined(1, "Bwork", 1, true),
            ApplyContext::default(),
            &mut Vec::new(),
        );
        state.apply(
            &enemy_defeated(1, "Bwork"),
            ApplyContext::default(),
            &mut Vec::new(),
        ); // ligne "est KO !" explicite, avant la fin

        let implicitly_defeated = state.apply(
            &combat_end(1, FightResult::Won),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        assert!(
            implicitly_defeated.is_empty(),
            "déjà crédité explicitement, le filet ne doit rien ajouter"
        );
    }

    /// `EnemyDefeated` couvre aussi bien "X est KO !" (allié) que "X est hors-combat !" (n'importe
    /// qui) — voir `FighterDamage::is_ko`. Régression visée : ne poser le drapeau que sur le
    /// combattant nommé, jamais sur tout le camp. Le versant synchro du même signal est couvert par
    /// `le_payload_de_synchro_transmet_le_ko_dun_allie`.
    #[test]
    fn enemy_defeated_marque_is_ko_meme_pour_un_allie() {
        let mut state = SessionState::default();
        state.apply(
            &fighter_joined(1, "Oumbra", 8, false), // allié confirmé (isControlledByAI=false)
            ApplyContext::default(),
            &mut Vec::new(),
        );
        state.apply(
            &fighter_joined(1, "Bwork", 1, true),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        state.apply(
            &enemy_defeated(1, "Oumbra"), // "Oumbra est KO !"
            ApplyContext::default(),
            &mut Vec::new(),
        );

        let fighters = &state.fights[&1].snapshot.fighters;
        assert!(fighters.iter().find(|f| f.name == "Oumbra").unwrap().is_ko);
        assert!(!fighters.iter().find(|f| f.name == "Bwork").unwrap().is_ko);
    }

    /// Une fuite n'est PAS un KO (`is_ko` doit rester `false`) — contrairement à `resolved_enemies`
    /// (partagé entre les deux), volontairement posé par `EnemyFled` pour empêcher le filet de
    /// rattrapage de `CombatEnd` de créditer à tort un fuyard comme vaincu (voir ce test juste en
    /// dessous, `filet_de_rattrapage_ne_credite_jamais_un_ennemi_en_fuite`), mais sans effet sur
    /// l'affichage.
    #[test]
    fn enemy_fled_ne_marque_jamais_is_ko() {
        let mut state = SessionState::default();
        state.apply(
            &fighter_joined(1, "Mimique", 1, true),
            ApplyContext::default(),
            &mut Vec::new(),
        );
        state.apply(
            &enemy_fled(1, "Mimique"),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        assert!(!state.fights[&1].snapshot.fighters[0].is_ko);
    }

    /// Demande explicite de l'utilisateur (cas des mimiques, voir `registerFightFlee` côté web) :
    /// une fuite n'est jamais requalifiée en victoire sous prétexte que le reste de l'équipe a
    /// gagné.
    #[test]
    fn filet_de_rattrapage_ne_credite_jamais_un_ennemi_en_fuite() {
        let mut state = SessionState::default();
        state.apply(
            &fighter_joined(1, "Mimique", 1, true),
            ApplyContext::default(),
            &mut Vec::new(),
        );
        state.apply(
            &enemy_fled(1, "Mimique"),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        let implicitly_defeated = state.apply(
            &combat_end(1, FightResult::Won),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        assert!(implicitly_defeated.is_empty());
    }

    #[test]
    fn filet_de_rattrapage_ne_sapplique_pas_sur_une_defaite() {
        let mut state = SessionState::default();
        state.apply(
            &fighter_joined(1, "Bwork", 1, true),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        let implicitly_defeated = state.apply(
            &combat_end(1, FightResult::Lost),
            ApplyContext::default(),
            &mut Vec::new(),
        );

        assert!(implicitly_defeated.is_empty());
    }

    // --- L5, §7.1 : événements d'historique complétés (2026-09-02) ------------------------------

    fn xp_gain(fight_id: i64, character: &str, amount: i64) -> LogEntry {
        LogEntry::XpGain {
            time: "12:00:03,000".to_string(),
            character: character.to_string(),
            amount,
            fight_id: Some(fight_id),
        }
    }

    fn damage_with_spell(
        fight_id: i64,
        attacker: &str,
        spell: &str,
        element: DamageElement,
        amount: i64,
    ) -> LogEntry {
        LogEntry::Damage {
            time: "12:00:01,000".to_string(),
            target: "cible".to_string(),
            attacker: attacker.to_string(),
            spell: spell.to_string(),
            element,
            amount,
            fight_id: Some(fight_id),
        }
    }

    fn heal_with_spell(
        fight_id: i64,
        attacker: &str,
        spell: &str,
        element: DamageElement,
        amount: i64,
    ) -> LogEntry {
        LogEntry::Heal {
            time: "12:00:01,000".to_string(),
            target: "cible".to_string(),
            attacker: attacker.to_string(),
            spell: spell.to_string(),
            element,
            amount,
            fight_id: Some(fight_id),
        }
    }

    /// Une ligne « <cible>: <valeur> Armure (<source>) » telle que le parser vendu l'émet — sans
    /// élément (le log n'en porte jamais sur cette ligne, voir `FighterDamage::armor_spells`).
    fn armor_with_spell(fight_id: i64, attacker: &str, spell: &str, amount: i64) -> LogEntry {
        LogEntry::Armor {
            time: "12:00:01,000".to_string(),
            target: "cible".to_string(),
            attacker: attacker.to_string(),
            spell: spell.to_string(),
            amount,
            fight_id: Some(fight_id),
        }
    }

    /// Extrait le seul `FightPayload` d'une liste de `SyncEvent` — panique si absent/ambigu,
    /// pratique pour les assertions de ces tests (un seul combat terminé par scénario).
    fn only_fight_payload(events: &[SyncEvent]) -> &FightPayload {
        let fights: Vec<&FightPayload> = events
            .iter()
            .filter_map(|e| match &e.payload {
                HistoryPayload::Fight(f) => Some(f),
                _ => None,
            })
            .collect();
        assert_eq!(fights.len(), 1, "un seul FightPayload attendu");
        fights[0]
    }

    fn only_purchase_payload(events: &[SyncEvent]) -> &PurchasePayload {
        let purchases: Vec<&PurchasePayload> = events
            .iter()
            .filter_map(|e| match &e.payload {
                HistoryPayload::Purchase(p) => Some(p),
                _ => None,
            })
            .collect();
        assert_eq!(purchases.len(), 1, "un seul PurchasePayload attendu");
        purchases[0]
    }

    /// Régression réelle (retour utilisateur, 2026-09-04) : un combat restauré depuis
    /// `fight_store` (overlay redémarré en cours de combat) doit garder son `started_at_ms`
    /// d'origine, pas retomber sur l'epoch — voir la doc de `FightWorking::started_at_ms`. Avant
    /// le correctif, `duration_ms` valait `fin - 0`, soit l'horodatage complet de fin (plusieurs
    /// dizaines d'années en ms) : bien au-delà de la colonne Postgres `integer` (32 bits) qui le
    /// reçoit côté serveur, provoquant une exception non gérée (500) qui bloquait la
    /// synchronisation de tout le lot envoyé avec ce combat.
    #[test]
    fn combat_restaure_garde_une_duree_saine_apres_sa_fin() {
        let mut state = SessionState::default();
        state.apply(
            &LogEntry::LogDateAnchor {
                time: "00:00:00,000".to_string(),
                year: 2026,
                month: 9,
                day: 3,
            },
            ApplyContext::default(),
            &mut Vec::new(),
        );
        let started_at_ms = state.date_tracker.full_timestamp_ms("12:00:00,000");

        state.restore_fight(FightSnapshot {
            fight_id: 42,
            ongoing: true,
            result: None,
            fighters: Vec::new(),
            started_at_ms,
            last_ally_caster: None,
            last_enemy_caster: None,
        });

        let mut events = Vec::new();
        state.apply(
            &combat_end(42, FightResult::Won),
            ApplyContext::default(),
            &mut events,
        );

        let duration_ms = only_fight_payload(&events)
            .duration_ms
            .expect("duration_ms attendu pour un combat terminé");
        assert_eq!(
            duration_ms, 2000,
            "12:00:00,000 → 12:00:02,000 (voir combat_end)"
        );
        assert!(
            duration_ms < i32::MAX as i64,
            "doit tenir dans la colonne Postgres `integer` (32 bits) — {duration_ms}"
        );
    }

    /// Régression réelle (retour utilisateur, 2026-09-04, captures à l'appui) : redémarrer
    /// l'overlay en plein combat dupliquait chaque allié/ennemi déjà affiché. Cause : `wakfu.log`
    /// non rotaté est rejoué en entier depuis le début (voir `Tailer::poll`), donc un combat
    /// restauré depuis `fight_store` revoit les MÊMES lignes `[_FL_]` qui l'avaient déjà peuplé
    /// avant l'arrêt — sans distinguo, chacune ajoutait un doublon (`upsert_fighter` ne fusionne
    /// jamais, voir sa doc). Ce test rejoue exactement ce scénario : restauration, puis rattrapage
    /// (`in_initial_sweep: true`) des mêmes jointures.
    #[test]
    fn rattrapage_apres_restauration_ne_duplique_pas_les_combattants_deja_connus() {
        let mut state = SessionState::default();
        state.restore_fight(FightSnapshot {
            fight_id: 7,
            ongoing: true,
            result: None,
            fighters: vec![
                FighterDamage {
                    name: "Oumbra".to_string(),
                    is_ally: true,
                    total_damage: 120,
                    total_heal: 0,
                    total_armor: 0,
                    class_name: None,
                    gender: Gender::M,
                    xp_gained: 0,
                    spells: HashMap::new(),
                    heal_spells: HashMap::new(),
                    armor_spells: HashMap::new(),
                    turn_spells: Default::default(),
                    is_ko: false,
                    last_turn_casts: Vec::new(),
                    last_turn: 0,
                    breed: None,
                },
                FighterDamage {
                    name: "Bwork".to_string(),
                    is_ally: false,
                    total_damage: 0,
                    total_heal: 0,
                    total_armor: 0,
                    class_name: None,
                    gender: Gender::M,
                    xp_gained: 0,
                    spells: HashMap::new(),
                    heal_spells: HashMap::new(),
                    armor_spells: HashMap::new(),
                    turn_spells: Default::default(),
                    is_ko: false,
                    last_turn_casts: Vec::new(),
                    last_turn: 0,
                    breed: None,
                },
            ],
            started_at_ms: 1_757_000_000_000,
            last_ally_caster: None,
            last_enemy_caster: None,
        });

        let sweep_ctx = ApplyContext {
            in_initial_sweep: true,
            ..Default::default()
        };
        let mut events = Vec::new();
        // Rejeu, en rattrapage, des mêmes lignes `[_FL_]` que celles qui avaient déjà produit les
        // deux combattants restaurés ci-dessus (exactement ce qu'un `wakfu.log` non rotaté rejoue
        // au redémarrage).
        state.apply(
            &fighter_joined(7, "Oumbra", 9, false),
            sweep_ctx,
            &mut events,
        );
        state.apply(&fighter_joined(7, "Bwork", 0, true), sweep_ctx, &mut events);

        assert_eq!(
            state.fights[&7].snapshot.fighters.len(),
            2,
            "les lignes déjà connues rejouées en rattrapage ne doivent pas être dupliquées"
        );

        // Un VRAI nouvel homonyme rejoignant après le rattrapage (combat toujours en direct) doit
        // en revanche obtenir sa propre ligne, comme avant ce correctif.
        state.apply(
            &fighter_joined(7, "Bwork", 0, true),
            ApplyContext::default(), // in_initial_sweep: false — ligne lue en direct
            &mut events,
        );
        assert_eq!(
            state.fights[&7].snapshot.fighters.len(),
            3,
            "un homonyme rejoignant réellement après le rattrapage doit obtenir sa propre ligne"
        );
    }

    /// Régression du bug de FOND révélé par le correctif ci-dessus (retour utilisateur, base de
    /// production, 2026-09-05, `fights.fight_log_id` partagé par deux lignes `client_key`
    /// distinctes) : le test précédent prouve que l'AFFICHAGE n'est plus dupliqué, mais ne dit rien
    /// de la SIGNATURE — c'est pourtant elle qui détermine le `clientKey` final envoyé au serveur
    /// (`overlay_sync::queue::client_key`, `sha256(uid|kind|signature)`), donc l'idempotence
    /// `UNIQUE(user_id, client_key)` côté serveur. Avant ce correctif, la liste de participants
    /// utilisée par `fight_signature` (voir `sig_participants` dans `build_fight_sync_event`)
    /// changeait entre l'envoi d'origine et le renvoi post-redémarrage (combattant dupliqué au
    /// rattrapage), produisant un `clientKey` différent pour le MÊME combat — d'où une vraie ligne
    /// en double côté serveur (même `fight_log_id`, `client_key` distinct, `game_server`/`xp_gained`
    /// dégradés car reconstruits avant que le contexte du redémarrage ne soit rétabli). Ce test
    /// vérifie directement la propriété qui compte : la signature de fin de combat d'un combat
    /// redémarré-puis-rattrapé doit être IDENTIQUE à celle d'un combat strictement équivalent qui
    /// n'aurait jamais été interrompu.
    #[test]
    fn redemarrage_en_plein_combat_ne_change_pas_la_signature_finale() {
        fn fight_signature_of(events: &[SyncEvent]) -> String {
            events
                .iter()
                .find(|e| e.kind == HistoryEventKind::Fight)
                .expect("un événement de combat attendu")
                .signature
                .clone()
        }

        // Référence : le même combat, sans aucune interruption.
        let mut baseline = SessionState::default();
        let mut baseline_events = Vec::new();
        baseline.apply(
            &fighter_joined(7, "Oumbra", 9, false),
            ApplyContext::default(),
            &mut baseline_events,
        );
        baseline.apply(
            &fighter_joined(7, "Bwork", 0, true),
            ApplyContext::default(),
            &mut baseline_events,
        );
        baseline.apply(
            &combat_end(7, FightResult::Won),
            ApplyContext::default(),
            &mut baseline_events,
        );
        let baseline_signature = fight_signature_of(&baseline_events);

        // Même combat, mais l'overlay redémarre juste avant sa fin : restauration depuis
        // `fight_store` (mêmes combattants) puis rattrapage des mêmes lignes `[_FL_]` (`wakfu.log`
        // non rotaté rejoué depuis le début) avant que la VRAIE ligne de fin de combat n'arrive.
        let mut restarted = SessionState::default();
        restarted.restore_fight(FightSnapshot {
            fight_id: 7,
            ongoing: true,
            result: None,
            fighters: vec![
                FighterDamage {
                    name: "Oumbra".to_string(),
                    is_ally: true,
                    total_damage: 0,
                    total_heal: 0,
                    total_armor: 0,
                    class_name: None,
                    gender: Gender::M,
                    xp_gained: 0,
                    spells: HashMap::new(),
                    heal_spells: HashMap::new(),
                    armor_spells: HashMap::new(),
                    turn_spells: Default::default(),
                    is_ko: false,
                    last_turn_casts: Vec::new(),
                    last_turn: 0,
                    breed: None,
                },
                FighterDamage {
                    name: "Bwork".to_string(),
                    is_ally: false,
                    total_damage: 0,
                    total_heal: 0,
                    total_armor: 0,
                    class_name: None,
                    gender: Gender::M,
                    xp_gained: 0,
                    spells: HashMap::new(),
                    heal_spells: HashMap::new(),
                    armor_spells: HashMap::new(),
                    turn_spells: Default::default(),
                    is_ko: false,
                    last_turn_casts: Vec::new(),
                    last_turn: 0,
                    breed: None,
                },
            ],
            started_at_ms: 1_757_000_000_000,
            last_ally_caster: None,
            last_enemy_caster: None,
        });
        let sweep_ctx = ApplyContext {
            in_initial_sweep: true,
            ..Default::default()
        };
        let mut restarted_events = Vec::new();
        restarted.apply(
            &fighter_joined(7, "Oumbra", 9, false),
            sweep_ctx,
            &mut restarted_events,
        );
        restarted.apply(
            &fighter_joined(7, "Bwork", 0, true),
            sweep_ctx,
            &mut restarted_events,
        );
        restarted.apply(
            &combat_end(7, FightResult::Won),
            sweep_ctx,
            &mut restarted_events,
        );
        let restarted_signature = fight_signature_of(&restarted_events);

        assert_eq!(
            restarted_signature, baseline_signature,
            "un combat redémarré-puis-rattrapé doit produire EXACTEMENT la même signature (donc le \
             même clientKey) qu'un combat jamais interrompu, sous peine de doublon en base \
             (fights.fight_log_id partagé, client_key distinct)"
        );
    }

    #[test]
    fn xp_gagnee_est_ventilee_par_participant_et_totalisee_pour_le_combat() {
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(
            &fighter_joined(1, "Oumbra", 9, false),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &xp_gain(1, "Oumbra", 1000),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &xp_gain(1, "Oumbra", 500),
            ApplyContext::default(),
            &mut events,
        );
        // Un nom non résolu dans ce combat (ex. XP d'un combat concurrent mal routée) ne doit
        // créditer personne — miroir d'`isRosterMember` (fight roster, pas le compte).
        state.apply(
            &xp_gain(1, "Quidam", 999),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &combat_end(1, FightResult::Won),
            ApplyContext::default(),
            &mut events,
        );

        let fight = only_fight_payload(&events);
        assert_eq!(
            fight.xp_gained, 1500,
            "total du combat, XP non routée exclue"
        );
        assert_eq!(fight.participants[0].xp_gained, 1500);
    }

    #[test]
    fn degats_ventiles_par_sort_et_element_uniquement_pour_les_degats() {
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(
            &fighter_joined(1, "Oumbra", 9, false),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &damage_with_spell(1, "Oumbra", "Frappe", DamageElement::Feu, 100),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &damage_with_spell(1, "Oumbra", "Frappe", DamageElement::Feu, 50),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &damage_with_spell(1, "Oumbra", "Frappe", DamageElement::Air, 30),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &combat_end(1, FightResult::Won),
            ApplyContext::default(),
            &mut events,
        );

        let fight = only_fight_payload(&events);
        let spells = &fight.participants[0].spells;
        assert_eq!(spells.len(), 1, "un seul sort utilisé");
        assert_eq!(spells[0].spell, "Frappe");
        assert_eq!(spells[0].total, 180);
        assert_eq!(spells[0].by_element.get("Feu"), Some(&150));
        assert_eq!(spells[0].by_element.get("Air"), Some(&30));
        // Le même détail, tour par tour (tout au premier tour ici).
        assert_eq!(spells[0].by_turn.len(), 1);
        assert_eq!(spells[0].by_turn[0].turn, 1);
        assert_eq!(spells[0].by_turn[0].total, 180);
        assert_eq!(spells[0].by_turn[0].by_element.get("Feu"), Some(&150));
    }

    /// Armure DONNÉE et soins sont comptés pour les DEUX camps, chacun dans SON total et SA
    /// ventilation — jamais mélangés aux dégâts (`total_damage`/`spells` restent intacts).
    #[test]
    fn armure_et_soins_sont_captes_pour_les_deux_camps() {
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(
            &fighter_joined(1, "Oumbra", 9, false),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &fighter_joined(1, "Bouftou", 0, true),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &damage_with_spell(1, "Oumbra", "Frappe", DamageElement::Feu, 100),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &heal_with_spell(1, "Oumbra", "Mot Curatif", DamageElement::Eau, 40),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &heal_with_spell(1, "Oumbra", "Mot Curatif", DamageElement::Eau, 20),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &armor_with_spell(1, "Oumbra", "Armure Incandescente", 460),
            ApplyContext::default(),
            &mut events,
        );
        // Camp ennemi : un monstre qui se blinde et se soigne compte exactement pareil.
        state.apply(
            &armor_with_spell(1, "Bouftou", "Carapace", 75),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &heal_with_spell(1, "Bouftou", "Régénération", DamageElement::Inconnu, 33),
            ApplyContext::default(),
            &mut events,
        );

        let fight = state.fights.get(&1).expect("combat suivi");
        let allie = &fight.snapshot.fighters[0];
        assert_eq!(allie.total_damage, 100);
        assert_eq!(allie.total_heal, 60);
        assert_eq!(allie.total_armor, 460);
        assert_eq!(
            allie
                .heal_spells
                .get("Mot Curatif")
                .and_then(|e| e.get("Eau")),
            Some(&60),
            "deux soins du même sort s'additionnent dans la même case"
        );
        assert_eq!(
            allie
                .armor_spells
                .get("Armure Incandescente")
                .and_then(|e| e.get("Inconnu")),
            Some(&460),
            "une ligne d'armure ne porte jamais d'élément"
        );
        assert!(
            !allie.spells.contains_key("Mot Curatif")
                && !allie.spells.contains_key("Armure Incandescente"),
            "ni soin ni armure ne doit atterrir dans la ventilation des dégâts"
        );

        let ennemi = &fight.snapshot.fighters[1];
        assert_eq!(ennemi.total_armor, 75);
        assert_eq!(ennemi.total_heal, 33);
        assert_eq!(ennemi.total_damage, 0);
    }

    /// Le payload envoyé au serveur porte les trois grandeurs, chacune avec sa ventilation — le
    /// serveur les stocke depuis le 2026-09-14 (`fight_participants.heal`/`armor`), exactement
    /// comme le client web les envoie de son côté.
    #[test]
    fn le_payload_de_synchro_porte_soin_et_armure_ventiles() {
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(
            &fighter_joined(1, "Fayto", 1, false),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &damage_with_spell(1, "Fayto", "Frappe", DamageElement::Feu, 100),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &heal_with_spell(1, "Fayto", "Mot Curatif", DamageElement::Eau, 60),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &armor_with_spell(1, "Fayto", "Armure Incandescente", 460),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &combat_end(1, FightResult::Won),
            ApplyContext::default(),
            &mut events,
        );

        let fight = only_fight_payload(&events);
        let participant = &fight.participants[0];
        assert_eq!(participant.damage, 100);
        assert_eq!(participant.heal, 60);
        assert_eq!(participant.armor, 460);
        assert_eq!(participant.heal_spells.len(), 1);
        assert_eq!(participant.heal_spells[0].spell, "Mot Curatif");
        assert_eq!(participant.heal_spells[0].total, 60);
        assert_eq!(participant.armor_spells[0].spell, "Armure Incandescente");
        assert_eq!(
            participant.armor_spells[0].by_element.get("Inconnu"),
            Some(&460),
            "une ligne d'armure ne porte jamais d'élément"
        );
        assert_eq!(
            participant.spells.len(),
            1,
            "la ventilation des dégâts ne contient que le sort de dégâts"
        );
    }

    /// Un allié mis KO part `defeated: true` vers le compte, exactement comme le client web le
    /// transmet (`buildEntityDamageRows` ne consulte jamais le camp). Régression corrigée le
    /// 2026-09-17 (remontée utilisateur) : `build_fight_sync_event` forçait `(false, false)` dès
    /// que `is_ally`, l'état KO des personnages du joueur n'atteignait donc jamais
    /// `fight_participants.defeated` et un combat rechargé depuis l'archive affichait toute
    /// l'équipe debout. L'ennemi du même combat, jamais résolu explicitement, vérifie au passage
    /// que le filet de rattrapage de `CombatEnd` reste, lui, réservé aux ennemis.
    #[test]
    fn le_payload_de_synchro_transmet_le_ko_dun_allie() {
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(
            &fighter_joined(1, "Oumbra", 8, false),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &fighter_joined(1, "Caliburnus", 9, false),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &fighter_joined(1, "Bwork", 1, true),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &enemy_defeated(1, "Oumbra"), // "Oumbra est KO !"
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &combat_end(1, FightResult::Won),
            ApplyContext::default(),
            &mut events,
        );

        let fight = only_fight_payload(&events);
        let participant = |name: &str| {
            fight
                .participants
                .iter()
                .find(|p| p.name == name)
                .unwrap_or_else(|| panic!("participant {name} absent du payload"))
        };

        let ko = participant("Oumbra");
        assert_eq!(ko.side, FightSide::Ally);
        assert!(ko.defeated, "un allié mis KO doit partir defeated");
        assert!(!ko.fled);

        let debout = participant("Caliburnus");
        assert!(
            !debout.defeated,
            "un allié jamais mis KO ne doit pas partir defeated"
        );

        assert!(
            participant("Bwork").defeated,
            "le filet de rattrapage d'un combat gagné crédite l'ennemi jamais résolu"
        );
    }

    /// Miroir du filtre déjà en place pour les dégâts (`les_degats_bruts_dune_invocation_ne_
    /// creditent_personne`) : une invocation dont le parser n'a pas réattribué l'action à son
    /// invocateur ne se voit jamais créditer sa propre ligne d'armure ou de soin.
    #[test]
    fn armure_et_soins_bruts_dune_invocation_ne_creditent_personne() {
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(
            &fighter_joined(1, "Fayto", 9, false),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &LogEntry::FighterJoined {
                time: "12:00:00,000".to_string(),
                fight_id: 1,
                name: "Dark Lapino".to_string(),
                breed: 0,
                fighter_id: 424_242,
                is_controlled_by_ai: true,
                summoned_by: Some("Fayto".to_string()),
            },
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &armor_with_spell(1, "Dark Lapino", "Ronce", 50),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &heal_with_spell(1, "Dark Lapino", "Ronce", DamageElement::Eau, 30),
            ApplyContext::default(),
            &mut events,
        );

        let fight = state.fights.get(&1).expect("combat suivi");
        assert_eq!(
            fight.snapshot.fighters.len(),
            1,
            "l'invocation n'a jamais sa propre ligne"
        );
        assert_eq!(fight.snapshot.fighters[0].total_armor, 0);
        assert_eq!(fight.snapshot.fighters[0].total_heal, 0);
    }

    /// Compatibilité ascendante d'un `fight-*.json` persisté avant ces trois champs (voir
    /// `fight_store.rs`) : il reste chargeable, armure à `0` et ventilations vides.
    #[test]
    fn armure_et_soins_ventiles_replis_par_defaut_a_la_relecture() {
        let json = r#"{"name":"Oumbra","is_ally":true,"total_damage":10,"total_heal":5,
            "class_name":null,"gender":"m"}"#;
        let fighter: FighterDamage = serde_json::from_str(json).expect("relecture");
        assert_eq!(fighter.total_armor, 0);
        assert!(fighter.heal_spells.is_empty());
        assert!(fighter.armor_spells.is_empty());
    }

    #[test]
    fn nombre_de_tours_incremente_quand_un_siege_rejoue_dans_le_meme_tour() {
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(
            &fighter_joined(1, "Alpha", 9, false),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &fighter_joined(1, "Beta", 9, false),
            ApplyContext::default(),
            &mut events,
        );

        // Tour 1 : Alpha puis Beta jouent chacun une fois — aucun siège ne rejoue encore.
        state.apply(
            &spell_cast(1, "Alpha"),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(&spell_cast(1, "Beta"), ApplyContext::default(), &mut events);
        // Tour 2 : Alpha rejoue — son siège a déjà joué ce tour-ci, le tour boucle.
        state.apply(
            &spell_cast(1, "Alpha"),
            ApplyContext::default(),
            &mut events,
        );
        state.apply(&spell_cast(1, "Beta"), ApplyContext::default(), &mut events);

        state.apply(
            &combat_end(1, FightResult::Won),
            ApplyContext::default(),
            &mut events,
        );

        let fight = only_fight_payload(&events);
        assert_eq!(fight.turns, 2, "deux tours complets joués");
    }

    fn sample_catalog() -> CatalogIndex {
        CatalogIndex::from_json(&serde_json::json!({
            "items": [[100, "Larme d'Ogrest", 1, 1, 0, 1]],
            "monsters": [
                [200, "El Pochito", "1", -1, 1, 0, 0],
                // Pas boss (isBoss=0) — sert de "salle" pour les tests de regroupement de donjon.
                [201, "Salle Larventura", "2", -1, 0, 0, 0],
            ],
        }))
    }

    #[test]
    fn monster_id_et_item_id_resolus_via_le_catalogue() {
        let catalog = sample_catalog();
        let ctx = ApplyContext {
            catalog: Some(&catalog),
            ..Default::default()
        };
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(&fighter_joined(1, "El Pochito", 1, true), ctx, &mut events);
        state.apply(
            &LogEntry::Loot {
                time: "12:00:01,500".to_string(),
                item: "Larme d'Ogrest".to_string(),
                quantity: 1,
                fight_id: Some(1),
            },
            ctx,
            &mut events,
        );
        state.apply(&combat_end(1, FightResult::Won), ctx, &mut events);

        let fight = only_fight_payload(&events);
        assert_eq!(fight.participants[0].monster_id, Some(200));
        assert_eq!(fight.loot[0].item_id, Some(100));
        assert_eq!(
            fight.loot[0].item_name, None,
            "mutuellement exclusif avec itemId"
        );
    }

    /// Non-régression : un même objet ramassé en plusieurs lignes `[_LO_]` distinctes au sein d'un
    /// même combat (butin lâché par plusieurs monstres) doit être fusionné en UNE seule ligne
    /// `FightPayload::loot` avec la quantité totale — pas une ligne par ramassage brut. Sans la
    /// fusion dans `SessionState::apply`, le front affichait 3 lignes "Eclats x48" pour les combats
    /// synchronisés par l'overlay là où la lecture directe du log affiche une seule ligne
    /// "Eclats x144".
    #[test]
    fn butin_du_meme_objet_fusionne_en_une_seule_ligne() {
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(
            &fighter_joined(1, "El Pochito", 1, true),
            ApplyContext::default(),
            &mut events,
        );
        for _ in 0..3 {
            state.apply(
                &LogEntry::Loot {
                    time: "12:00:01,500".to_string(),
                    item: "Eclats".to_string(),
                    quantity: 48,
                    fight_id: Some(1),
                },
                ApplyContext::default(),
                &mut events,
            );
        }
        state.apply(
            &combat_end(1, FightResult::Won),
            ApplyContext::default(),
            &mut events,
        );

        let fight = only_fight_payload(&events);
        assert_eq!(fight.loot.len(), 1, "une seule ligne pour \"Eclats\"");
        assert_eq!(fight.loot[0].item_name.as_deref(), Some("Eclats"));
        assert_eq!(fight.loot[0].quantity, 144);
    }

    #[test]
    fn game_server_deduit_du_dernier_personnage_du_roster_reconnu() {
        // `Engine::notice_character`/`current_game_server` ne sont testés qu'indirectement ici
        // (via `ApplyContext::game_server` déjà résolu) : `SessionState::apply` lui-même ne fait
        // que STAMPER la valeur reçue sur les payloads construits, jamais sa propre déduction.
        let ctx = ApplyContext {
            game_server: Some("pandora"),
            ..Default::default()
        };
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(&fighter_joined(1, "Oumbra", 9, false), ctx, &mut events);
        state.apply(&combat_end(1, FightResult::Won), ctx, &mut events);

        assert_eq!(
            only_fight_payload(&events).game_server.as_deref(),
            Some("pandora")
        );
    }

    #[test]
    fn kamas_hdv_sans_achat_adjacent_est_detecte_en_fin_de_lot() {
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(
            &LogEntry::KamaGain {
                time: "12:00:00,000".to_string(),
                amount: 5000,
                fight_id: None,
            },
            ApplyContext::default(),
            &mut events,
        );
        assert!(events.is_empty(), "en attente jusqu'à la fin du lot");
        state.flush_pending_hdv_kama_gain(ApplyContext::default(), &mut events);

        let purchase = only_purchase_payload(&events);
        assert_eq!(purchase.item_name.as_deref(), Some(HDV_KAMAS_SALE_ITEM));
        assert_eq!(purchase.item_id, None);
        assert_eq!(purchase.quantity, 0);
        assert_eq!(purchase.total_cost, 5000);
    }

    #[test]
    fn kamas_hdv_annule_si_explique_par_un_echange_tout_juste_conclu() {
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(
            &LogEntry::KamaGain {
                time: "12:00:00,000".to_string(),
                amount: 5000,
                fight_id: None,
            },
            ApplyContext::default(),
            &mut events,
        );
        state.apply(
            &LogEntry::TradeCompleted {
                time: "12:00:00,500".to_string(), // 500 ms plus tard, dans PURCHASE_WINDOW_MS
                sides: [
                    crate::model::TradeSide {
                        player_name: "Oumbra".to_string(),
                        items: Vec::new(),
                        kamas: 5000,
                    },
                    crate::model::TradeSide {
                        player_name: "Peer".to_string(),
                        items: Vec::new(),
                        kamas: 0,
                    },
                ],
            },
            ApplyContext::default(),
            &mut events,
        );
        state.flush_pending_hdv_kama_gain(ApplyContext::default(), &mut events);

        assert!(
            events.iter().all(|e| !matches!(&e.payload, HistoryPayload::Purchase(p) if p.item_name.as_deref() == Some(HDV_KAMAS_SALE_ITEM))),
            "expliqué par l'échange, ne doit jamais devenir une vente HDV"
        );
    }

    #[test]
    fn dungeon_id_resolu_quand_ce_combat_contient_son_propre_boss() {
        let catalog = sample_catalog(); // "El Pochito", id 200, isBoss=1
        let dungeons = DungeonIndex::from_json(&serde_json::json!([
            { "id": 65, "fr": "Larventura", "en": "x", "es": "x", "pt": "x",
              "bossMonsterId": [200], "monsterFamilyId": [], "type": "TWO_ROOMS" },
        ]));
        let ctx = ApplyContext {
            catalog: Some(&catalog),
            dungeons: Some(&dungeons),
            ..Default::default()
        };
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(&fighter_joined(1, "El Pochito", 1, true), ctx, &mut events);
        state.apply(&combat_end(1, FightResult::Won), ctx, &mut events);

        let fight = only_fight_payload(&events);
        assert_eq!(fight.dungeon_id, Some(65));
        // Cas "propre représentant" (§7.1 de `history.rs`) : la graine du run == la signature du
        // combat lui-même.
        assert_eq!(
            fight.dungeon_run_signature,
            Some(fight_signature(
                "12:00:02,000",
                1,
                true,
                &[("El Pochito".to_string(), 0)]
            ))
        );
    }

    #[test]
    fn dungeon_id_reste_none_hors_donjon_connu() {
        let catalog = sample_catalog();
        let ctx = ApplyContext {
            catalog: Some(&catalog),
            dungeons: Some(&DungeonIndex::from_json(&serde_json::json!([]))),
            ..Default::default()
        };
        let mut state = SessionState::default();
        let mut events = Vec::new();
        state.apply(&fighter_joined(1, "El Pochito", 1, true), ctx, &mut events);
        state.apply(&combat_end(1, FightResult::Won), ctx, &mut events);

        let fight = only_fight_payload(&events);
        assert_eq!(fight.dungeon_id, None);
        assert_eq!(fight.dungeon_run_signature, None);
    }

    /// Test d'intégration bout en bout du regroupement multi-salles (L5, §7.1) : une salle gagnée
    /// AVANT que son boss n'ait jamais été rencontré part d'abord sans rattachement (le boss n'est
    /// pas encore dans l'historique connu, voir `resolve_dungeon_assignment`) ; dès que le boss se
    /// termine à son tour, la salle DÉJÀ ENVOYÉE est rebâtie et renvoyée avec le MÊME `dungeonId`
    /// et la MÊME graine de run que le boss (miroir de `HistorySyncService.recordFight`, boucle
    /// `assignment.siblings`).
    #[test]
    fn run_de_donjon_multi_salles_renvoie_les_siblings_avec_le_meme_dungeon_run_key() {
        let catalog = sample_catalog();
        let dungeons = DungeonIndex::from_json(&serde_json::json!([
            { "id": 65, "fr": "Larventura", "en": "x", "es": "x", "pt": "x",
              "bossMonsterId": [200], "monsterFamilyId": [], "type": "TWO_ROOMS",
              "hasPreBossArchi": false },
        ]));
        let ctx = ApplyContext {
            catalog: Some(&catalog),
            dungeons: Some(&dungeons),
            ..Default::default()
        };
        let mut state = SessionState::default();
        let mut events = Vec::new();

        // Salle (fight 1), gagnée : aucun boss dedans -> pas de rattachement pour l'instant.
        state.apply(
            &fighter_joined(1, "Salle Larventura", 1, true),
            ctx,
            &mut events,
        );
        state.apply(&combat_end(1, FightResult::Won), ctx, &mut events);
        assert_eq!(events.len(), 1);
        assert_eq!(only_fight_payload(&events).dungeon_id, None);
        events.clear();

        // Boss (fight 2), gagné à son tour : le run se complète — la salle 1 doit être RENVOYÉE.
        state.apply(&fighter_joined(2, "El Pochito", 1, true), ctx, &mut events);
        state.apply(&combat_end(2, FightResult::Won), ctx, &mut events);

        assert_eq!(
            events.len(),
            2,
            "le boss ET la salle (sibling) doivent repartir"
        );
        let fights: std::collections::HashMap<i64, &FightPayload> = events
            .iter()
            .filter_map(|e| match &e.payload {
                HistoryPayload::Fight(f) => Some((f.fight_id.unwrap(), f)),
                _ => None,
            })
            .collect();
        let boss = fights[&2];
        let salle = fights[&1];
        assert_eq!(boss.dungeon_id, Some(65));
        assert_eq!(salle.dungeon_id, Some(65));
        assert!(boss.dungeon_run_signature.is_some());
        assert_eq!(
            boss.dungeon_run_signature, salle.dungeon_run_signature,
            "même graine de run pour tout le run"
        );
        // La graine du run est la signature PROPRE du combat de boss (représentant) — miroir de
        // « dungeonRunKey du run == clientKey du boss lui-même ».
        assert_eq!(
            boss.dungeon_run_signature,
            Some(fight_signature(
                "12:00:02,000",
                2,
                true,
                &[("El Pochito".to_string(), 0)]
            ))
        );
        // La salle garde SA PROPRE signature d'identité (celle qui la dédoublonne), distincte de
        // la graine de run partagée.
        assert_ne!(salle.dungeon_run_signature, None);
        assert_eq!(
            fights[&1].dungeon_id, fights[&2].dungeon_id,
            "les deux combats du run partagent le même donjon"
        );
    }

    /// Complète le test précédent : une victoire plus ANCIENNE contre le même boss n'est jamais
    /// fusionnée dans le run le plus récent (miroir de `groupDungeonRuns`, étape 1) — deux clears
    /// distincts de Larventura restent deux runs séparés, chacun avec sa propre graine.
    #[test]
    fn deux_clears_successifs_du_meme_donjon_restent_deux_runs_distincts() {
        let catalog = sample_catalog();
        let dungeons = DungeonIndex::from_json(&serde_json::json!([
            { "id": 65, "fr": "Larventura", "en": "x", "es": "x", "pt": "x",
              "bossMonsterId": [200], "monsterFamilyId": [], "type": "TWO_ROOMS",
              "hasPreBossArchi": false },
        ]));
        let ctx = ApplyContext {
            catalog: Some(&catalog),
            dungeons: Some(&dungeons),
            ..Default::default()
        };
        let mut state = SessionState::default();
        let mut events = Vec::new();

        // Premier clear complet : salle (1) puis boss (2).
        state.apply(
            &fighter_joined(1, "Salle Larventura", 1, true),
            ctx,
            &mut events,
        );
        state.apply(&combat_end(1, FightResult::Won), ctx, &mut events);
        state.apply(&fighter_joined(2, "El Pochito", 1, true), ctx, &mut events);
        state.apply(&combat_end(2, FightResult::Won), ctx, &mut events);
        events.clear();

        // Second clear complet, indépendant : salle (3) puis boss (4). La salle 3 part d'abord
        // sans rattachement (boss 4 pas encore connu, même comportement que le premier test) —
        // on vide `events` juste après pour n'observer QUE ce que déclenche la fin du boss.
        state.apply(
            &fighter_joined(3, "Salle Larventura", 1, true),
            ctx,
            &mut events,
        );
        state.apply(&combat_end(3, FightResult::Won), ctx, &mut events);
        events.clear();
        state.apply(&fighter_joined(4, "El Pochito", 1, true), ctx, &mut events);
        state.apply(&combat_end(4, FightResult::Won), ctx, &mut events);

        assert_eq!(
            events.len(),
            2,
            "le boss ET son sibling (3) repartent, jamais 1/2"
        );
        let fights: std::collections::HashMap<i64, &FightPayload> = events
            .iter()
            .filter_map(|e| match &e.payload {
                HistoryPayload::Fight(f) => Some((f.fight_id.unwrap(), f)),
                _ => None,
            })
            .collect();
        assert!(fights.contains_key(&3));
        assert!(fights.contains_key(&4));
        assert_eq!(
            fights[&3].dungeon_run_signature,
            fights[&4].dungeon_run_signature
        );
    }
}
