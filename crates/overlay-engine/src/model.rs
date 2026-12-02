//! Entrées produites par le parseur natif (`log_parser`) — miroir, à l'origine, de
//! `log-entry.model.ts` du site, dont le `LogParser` tournait sous QuickJS jusqu'au 2026-12-02.
//! Les attributs `serde` (noms camelCase) datent de cette époque, où chaque lot traversait la
//! frontière JS en JSON ; ils restent, sans coût, pour qui voudrait sérialiser une entrée.
//!
//! Champs renommés depuis le camelCase TS (`fightId`, `isControlledByAI`, …) vers le snake_case
//! Rust via `#[serde(rename = "...")]`, un par un plutôt que `rename_all_fields` — plus verbeux,
//! mais sans dépendre d'une version précise de `serde` pour cette fonctionnalité.

use serde::{Deserialize, Serialize};

/// Éléments de dégâts/soins reconnus — miroir de `DamageElement`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum DamageElement {
    Neutre,
    Terre,
    Feu,
    Eau,
    Air,
    #[serde(rename = "Lumière")]
    Lumiere,
    Stasis,
    Inconnu,
}

/// Canaux de chat — miroir de `ChatChannelKey`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatChannel {
    Proximite,
    Groupe,
    Guilde,
    Recrutement,
    Commerce,
    Communaute,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TradeItem {
    pub name: String,
    pub quantity: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TradeSide {
    #[serde(rename = "playerName")]
    pub player_name: String,
    pub items: Vec<TradeItem>,
    pub kamas: i64,
}

/// Une entrée de `wakfu.log` reconnue par le parseur — voir `log_parser` pour la règle qui
/// produit chaque variante.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum LogEntry {
    Chat {
        time: String,
        channel: ChatChannel,
        #[serde(rename = "channelLabel")]
        channel_label: String,
        author: String,
        message: String,
    },
    KamaGain {
        time: String,
        amount: i64,
        #[serde(rename = "fightId")]
        fight_id: Option<i64>,
    },
    KamaLoss {
        time: String,
        amount: i64,
    },
    XpGain {
        time: String,
        character: String,
        amount: i64,
        #[serde(rename = "fightId")]
        fight_id: Option<i64>,
    },
    SpellCast {
        time: String,
        caster: String,
        spell: String,
        critical: bool,
        #[serde(rename = "fightId")]
        fight_id: Option<i64>,
    },
    Damage {
        time: String,
        target: String,
        attacker: String,
        spell: String,
        element: DamageElement,
        amount: i64,
        #[serde(rename = "fightId")]
        fight_id: Option<i64>,
    },
    Heal {
        time: String,
        target: String,
        attacker: String,
        spell: String,
        element: DamageElement,
        amount: i64,
        #[serde(rename = "fightId")]
        fight_id: Option<i64>,
    },
    Armor {
        time: String,
        target: String,
        attacker: String,
        spell: String,
        amount: i64,
        #[serde(rename = "fightId")]
        fight_id: Option<i64>,
    },
    EnemyDefeated {
        time: String,
        name: String,
        #[serde(rename = "fightId")]
        fight_id: Option<i64>,
    },
    EnemyFled {
        time: String,
        name: String,
        #[serde(rename = "fightId")]
        fight_id: Option<i64>,
    },
    CombatDefeatMarker {
        time: String,
        #[serde(rename = "fightId")]
        fight_id: Option<i64>,
    },
    /// Fin du tour d'un personnage DU JOUEUR (« N secondes reportées pour le tour suivant. »),
    /// tour passé sans sort compris — jamais émis pour un monstre ni pour l'allié d'un autre
    /// joueur (événement propre à l'overlay, voir `TURN_ENDED_RE`). Frontière de tour pour
    /// `session::FightWorking::register_fight_turn` : le lanceur suivant ouvre un nouveau tour
    /// même s'il porte le nom du précédent (deux monstres homonymes de part et d'autre d'un tour
    /// allié muet).
    TurnEnded {
        time: String,
        #[serde(rename = "carriedSeconds")]
        carried_seconds: i64,
        #[serde(rename = "fightId")]
        fight_id: Option<i64>,
    },
    CombatStart {
        time: String,
    },
    /// « Stopping cFC... » / « Starting cFC... » — arrêt ou lancement du client Wakfu lui-même.
    /// L'overlay détecte la coupure en amont du parseur (`Engine::is_client_cut_line`, qui
    /// reconnaît aussi la perte de connexion et la bannière de démarrage) : cette variante ne sert
    /// qu'à refermer une session marchand/HDV restée ouverte, voir
    /// `session::SessionState::in_market_occupation`.
    ClientLifecycle {
        time: String,
        event: ClientLifecycleEvent,
    },
    CombatEnd {
        time: String,
        #[serde(rename = "fightId")]
        fight_id: i64,
        result: FightResult,
    },
    Loot {
        time: String,
        item: String,
        quantity: i64,
        #[serde(rename = "fightId")]
        fight_id: Option<i64>,
    },
    MarketOccupation {
        time: String,
        active: bool,
    },
    /// « Vous avez perdu Nx <objet> . » — signal d'adjacence du cycle de démantèlement d'objet,
    /// jamais une statistique en soi : voir `session::SessionState::pending_item_loss`.
    ItemLoss {
        time: String,
        item: String,
        quantity: i64,
    },
    /// « Action [WALKON] performed on interactive element : <id> » — le joueur marche sur un
    /// élément interactif du décor (le pacte notamment, mais le signal est générique). Ouvre ou
    /// prolonge la fenêtre d'extraction de pacte, voir `session::SessionState::open_or_extend_pact_window`.
    InteractiveWalkon {
        time: String,
    },
    ChallengeResult {
        time: String,
        name: String,
        success: bool,
        #[serde(rename = "fightId")]
        fight_id: Option<i64>,
    },
    LogDateAnchor {
        time: String,
        year: i64,
        month: i64,
        day: i64,
    },
    FighterJoined {
        time: String,
        #[serde(rename = "fightId")]
        fight_id: i64,
        name: String,
        breed: i64,
        #[serde(rename = "fighterId")]
        fighter_id: i64,
        #[serde(rename = "isControlledByAI")]
        is_controlled_by_ai: bool,
        #[serde(rename = "summonedBy")]
        summoned_by: Option<String>,
    },
    TradeCompleted {
        time: String,
        sides: [TradeSide; 2],
    },
}

// `Serialize` sert à la persistance disque du combat en cours (voir `fight_store.rs`) —
// `FightSnapshot::result` doit rester (re)sérialisable même si sa valeur reste `None` tant que le
// combat n'est pas terminé (seuls les combats `ongoing` sont persistés, voir `fight_store::save_fight`).
/// Miroir de `ClientLifecycleEntry.event`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClientLifecycleEvent {
    Shutdown,
    Startup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FightResult {
    Won,
    Lost,
}

impl LogEntry {
    /// `time` (`HH:MM:SS,mmm`) est présent sur toutes les variantes — utile pour trier/afficher
    /// sans `match` exhaustif à chaque appelant.
    pub fn time(&self) -> &str {
        match self {
            LogEntry::Chat { time, .. }
            | LogEntry::KamaGain { time, .. }
            | LogEntry::KamaLoss { time, .. }
            | LogEntry::XpGain { time, .. }
            | LogEntry::SpellCast { time, .. }
            | LogEntry::Damage { time, .. }
            | LogEntry::Heal { time, .. }
            | LogEntry::Armor { time, .. }
            | LogEntry::EnemyDefeated { time, .. }
            | LogEntry::EnemyFled { time, .. }
            | LogEntry::CombatDefeatMarker { time, .. }
            | LogEntry::TurnEnded { time, .. }
            | LogEntry::CombatStart { time }
            | LogEntry::CombatEnd { time, .. }
            | LogEntry::Loot { time, .. }
            | LogEntry::ClientLifecycle { time, .. }
            | LogEntry::MarketOccupation { time, .. }
            | LogEntry::ItemLoss { time, .. }
            | LogEntry::InteractiveWalkon { time }
            | LogEntry::ChallengeResult { time, .. }
            | LogEntry::LogDateAnchor { time, .. }
            | LogEntry::FighterJoined { time, .. }
            | LogEntry::TradeCompleted { time, .. } => time,
        }
    }

    /// Accès en écriture à `time` (signature de déduplication du parseur, sans l'heure).
    pub fn time_mut(&mut self) -> &mut String {
        match self {
            LogEntry::Chat { time, .. }
            | LogEntry::KamaGain { time, .. }
            | LogEntry::KamaLoss { time, .. }
            | LogEntry::XpGain { time, .. }
            | LogEntry::SpellCast { time, .. }
            | LogEntry::Damage { time, .. }
            | LogEntry::Heal { time, .. }
            | LogEntry::Armor { time, .. }
            | LogEntry::EnemyDefeated { time, .. }
            | LogEntry::EnemyFled { time, .. }
            | LogEntry::CombatDefeatMarker { time, .. }
            | LogEntry::TurnEnded { time, .. }
            | LogEntry::CombatStart { time }
            | LogEntry::CombatEnd { time, .. }
            | LogEntry::Loot { time, .. }
            | LogEntry::ClientLifecycle { time, .. }
            | LogEntry::MarketOccupation { time, .. }
            | LogEntry::ItemLoss { time, .. }
            | LogEntry::InteractiveWalkon { time }
            | LogEntry::ChallengeResult { time, .. }
            | LogEntry::LogDateAnchor { time, .. }
            | LogEntry::FighterJoined { time, .. }
            | LogEntry::TradeCompleted { time, .. } => time,
        }
    }
}
