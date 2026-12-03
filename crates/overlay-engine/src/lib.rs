//! Frontière métier (docs/plan-architecture.md §2 et §9, lot L2) : transforme les `LineBatch`
//! d'`overlay-ingest` en `LogEntry` typés (parseur natif `log_parser`, port du `LogParser` de
//! `wakfu-companion`) puis en `SessionSnapshot` agrégé (Rust, voir `session.rs`) — les deux
//! premières briques que les panneaux de l'UI (L2) afficheront.

pub mod app_dirs;
pub mod catalog;
pub mod chat_alert;
pub mod class_breed;
pub mod dungeon;
pub mod dungeon_run;
pub mod fight_store;
pub mod history;
pub mod local_settings;
pub mod log_parser;
pub mod log_time;
pub mod model;
pub mod monster_family;
pub mod parser_engine;
pub mod profile;
pub mod quest_lines;
pub mod quest_progress;
pub mod quests;
pub mod recipe;
pub mod referentiel;
pub mod roster;
pub mod session;
pub mod spells;
pub mod watchlist;

pub use catalog::{
    CatalogIndex, IconKind, IconRef, ItemSuggestion, MonsterClassification, MonsterSuggestion,
    WakfuItemCategory, WakfuRarity,
};
pub use chat_alert::{
    channel_label, chat_filters_from_account_data, chat_filters_from_settings_json,
    chat_filters_to_settings_json, matching_filter, ChatAlert, ChatFilter, ChatFilterScope,
    CHAT_CHANNELS,
};
pub use dungeon::{DungeonEntry, DungeonIndex, WakfuDungeonType};
pub use history::{
    fight_signature, pact_extraction_signature, purchase_signature, quest_event, quest_signature,
    trade_signature, FightLootPayload, FightParticipantPayload, FightPayload, FightSide,
    FightSpellPayload, HistoryEventKind, HistoryPayload, PactExtractionItemPayload,
    PactExtractionPayload, PurchasePayload, QuestPayload, SyncEvent, TradeDirection,
    TradeItemPayload, TradePayload, HDV_KAMAS_SALE_ITEM,
};
pub use model::{
    ChatChannel, ClientLifecycleEvent, DamageElement, FightResult, LogEntry, TradeItem, TradeSide,
};
pub use monster_family::{MonsterFamilyEntry, MonsterFamilyIndex};
pub use parser_engine::{EngineError, LogParserEngine};
pub use profile::{
    find_enabled_sound_item, find_sound_item, AlertProfile, LootAlert, SoundItemEntry,
    DEFAULT_ALERT_DURATION_SECONDS, DEFAULT_SOUND_ITEM_NAMES, MAX_ALERT_DURATION_SECONDS,
    MIN_ALERT_DURATION_SECONDS,
};
pub use quest_lines::QuestBurst;
pub use quest_progress::{
    attribute as attribute_quest_success, period_start as quest_period_start, Attribution,
    PendingSuccess, QuestReset, QuestTracking, TrackedQuest,
};
pub use quests::{QuestEntry, QuestIcon, QuestIndex, QuestKind};
pub use recipe::{flatten_for_tracking, resolve_recipe, RecipeIngredient};
pub use roster::{Gender, Roster, RosterAccount, RosterCharacter, RosterIndex};
pub use session::{
    Engine, FightSnapshot, FighterDamage, LootItem, SessionSnapshot, SessionTotals,
    SpellCastRecord, MAX_LAST_TURN_CASTS,
};
pub use spells::{
    preload_embedded as preload_spell_indexes, referential_path, resolve_cast, resolve_spell,
    EffectEntry, EffectIndex, EffectKind, MonsterSpellIndex, ResolvedSpell, SpellEntry, SpellIndex,
    SpellTable,
};
pub use watchlist::{
    watchlist_from_settings_json, WatchlistAlert, WatchlistAlertReason, WatchlistEntry,
    WatchlistKind, WatchlistMode, DEFAULT_GROUP_ID,
};
