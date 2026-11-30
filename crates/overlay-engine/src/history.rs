//! Événements d'historique synchronisés vers le compte (L5, §7.1 du plan) — miroir Rust de
//! `history-event.model.ts` côté web : mêmes formes de payload, mêmes formules de signature.
//!
//! **Statut (2026-09-02, complété depuis le dépôt `wakfu-companion` local)** : la quasi-totalité
//! des champs listés comme volontairement partiels dans une itération précédente de ce module sont
//! désormais alimentés — ventilation par sort/élément (`spells`), `xpGained` par participant,
//! résolution `monsterId`/`itemId` via le catalogue (voir `session::build_fight_sync_event`),
//! `gameServer` (déduit du dernier personnage du roster reconnu dans le log — voir
//! `session::Engine::current_game_server`, miroir de `GameServerService`), et récupération de
//! kamas HDV sans achat adjacent (`HDV_KAMAS_SALE_ITEM`, voir `session::SessionState::apply` et
//! `considerHdvKamaGain`/`resolvePendingHdvKamaGain` côté `stats-store.service.ts`).
//!
//! **Regroupement de donjon multi-salles** : porté (`dungeon_run.rs`, `group_dungeon_runs`/
//! `find_dungeon_for_enemies`, câblé via `session::SessionState::resolve_dungeon_assignment`) —
//! mais, comme côté web (`HistorySyncService.resolveDungeonAssignment`), calculé uniquement sur
//! l'historique de LA SESSION LOCALE en cours (`self.fights`) : un run réparti entre web et
//! overlay (changement de client en plein donjon) n'est donc regroupé correctement par AUCUN des
//! deux calculs client. **Renforcé côté serveur (2026-09-03)** en complément (pas en remplacement) :
//! `server/history/dungeon-run.ts` (`wakfu-companion`) recalcule le même regroupement en autorité
//! après chaque envoi, sur tout l'historique connu du compte — couvre le cas cross-session/
//! cross-client qu'aucun calcul local ne peut voir, pour les deux clients à la fois.
//!
//! `turns` (nombre de tours) est porté (`session::FightWorking::turn_count`, miroir de
//! `registerFightTurn`/`turnSeatsSeen` côté web) — n'entre dans aucune signature/idempotence.
//!
//! Tous ces champs acceptent `null`/liste vide côté serveur (`server/history/parse.ts`) : un champ
//! non résolu (catalogue pas encore chargé, roster vide, personnage jamais reconnu) part donc tel
//! quel, jamais une erreur.

use std::collections::HashMap;

use serde::Serialize;

/// Type d'un événement d'historique — détermine l'endpoint (`endpoint()`) ET entre dans le calcul
/// du `clientKey` (`overlay_sync::queue::client_key`, formule `sha256(uid|kind|signature)`,
/// identique au web) : la chaîne renvoyée par `as_str` DOIT rester `"fight"`/`"purchase"`/
/// `"trade"` à l'identique de `HistoryEventKind` côté TS, jamais renommée sans coordination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HistoryEventKind {
    Fight,
    Purchase,
    Trade,
    Pact,
    /// Une quête ou un exploit réussi par un personnage (2026-11-30) — table `quest_completions`.
    Quest,
}

impl HistoryEventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            HistoryEventKind::Fight => "fight",
            HistoryEventKind::Purchase => "purchase",
            HistoryEventKind::Trade => "trade",
            HistoryEventKind::Pact => "pact",
            HistoryEventKind::Quest => "quest",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "fight" => Some(HistoryEventKind::Fight),
            "purchase" => Some(HistoryEventKind::Purchase),
            "trade" => Some(HistoryEventKind::Trade),
            "pact" => Some(HistoryEventKind::Pact),
            "quest" => Some(HistoryEventKind::Quest),
            _ => None,
        }
    }
}

/// Nom d'objet sentinelle d'une récupération de kamas à l'Hôtel de Vente — miroir exact de
/// `HDV_KAMAS_SALE_ITEM` (`stats-store.service.ts`) : un gain de kamas hors combat (`KamaGain`
/// sans `fightId`) non expliqué par un échange tout juste conclu est enregistré comme un
/// `PurchasePayload` avec ce nom, `quantity = 0` (ni `itemId` ni vraie quantité, uniquement le
/// montant dans `totalCost`) — même endpoint que l'achat classique, seul le nom sentinelle permet
/// de distinguer les deux dans la même table côté serveur (`fights.kamasFromHdvSales` vs
/// `kamasSpentOnPurchases`). Voir `session::SessionState::apply`.
pub const HDV_KAMAS_SALE_ITEM: &str = "__hdv_kamas_sale__";

/// `value.trim().to_lowercase()` — miroir de `normalize()` (`history-event.model.ts`). La
/// casse Unicode peut différer marginalement de `String.prototype.toLowerCase()` sur des scripts
/// non latins (non pertinent ici : noms de personnages/objets Wakfu, alphabet latin étendu).
fn normalize(value: &str) -> String {
    value.trim().to_lowercase()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FightSpellPayload {
    pub spell: String,
    pub total: i64,
    pub by_element: HashMap<String, i64>,
    /// La même ventilation, tour par tour (`SpellTurnBreakdown` du site, `byTurn`) — ce qui
    /// permet la vue « Tour » d'un combat de l'historique. Omise quand elle est vide (combat
    /// restauré d'une version antérieure) : le JSON reste alors celui d'avant.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub by_turn: Vec<FightSpellTurnPayload>,
}

/// Un tour d'un sort : son numéro (à partir de 1), son total et sa part par élément.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FightSpellTurnPayload {
    pub turn: i64,
    pub total: i64,
    pub by_element: HashMap<String, i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FightSide {
    Ally,
    Enemy,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FightParticipantPayload {
    pub side: FightSide,
    pub name: String,
    pub monster_id: Option<i64>,
    pub instance_index: i64,
    pub class_name: Option<String>,
    pub damage: i64,
    pub defeated: bool,
    pub fled: bool,
    pub spells: Vec<FightSpellPayload>,
    /// Soin produit et armure DONNÉE par ce combattant — les deux autres grandeurs du panneau
    /// Combat (voir `overlay_ui::panels::combat::CombatMetric`), transmises depuis le 2026-09-14
    /// comme le web les transmet désormais aussi : le serveur les stocke
    /// (`fight_participants.heal`/`armor`), et un combat rechargé depuis l'archive du compte les
    /// retrouve au lieu de n'avoir que les dégâts.
    pub heal: i64,
    pub armor: i64,
    /// Leur ventilation par sort, même forme que `spells` — `byElement` d'une ligne d'armure ne
    /// porte que `Inconnu` (une ligne « X: N Armure » ne cite jamais d'élément).
    pub heal_spells: Vec<FightSpellPayload>,
    pub armor_spells: Vec<FightSpellPayload>,
    pub xp_gained: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FightLootPayload {
    pub item_id: Option<i64>,
    pub item_name: Option<String>,
    pub quantity: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FightPayload {
    pub fight_id: Option<i64>,
    pub started_at: String,
    pub duration_ms: Option<i64>,
    pub won: bool,
    pub turns: i64,
    pub total_damage: i64,
    pub xp_gained: i64,
    pub kamas_gained: Option<i64>,
    pub game_server: Option<String>,
    /// Id Ankama du donjon de ce combat — résolu par `session::SessionState::
    /// resolve_dungeon_assignment` (`dungeon_run.rs::find_dungeon_for_enemies`/
    /// `group_dungeon_runs`, port complet : boss simple, brèche, brèche ultime, ET regroupement
    /// des salles précédant un boss connu de la session). `None` hors donjon, mais aussi pour une
    /// simple SALLE dont le boss du même run n'a pas encore été rencontré DANS CETTE SESSION —
    /// `resolve_dungeon_assignment` ne voit que l'historique de la session locale en cours (comme
    /// `HistorySyncService.resolveDungeonAssignment` côté web), jamais l'historique déjà synchronisé
    /// d'une session précédente ou d'un autre client. Ce cas résiduel (cross-session/cross-client)
    /// est comblé côté serveur (`server/history/dungeon-run.ts`, `wakfu-companion`), en complément :
    /// une salle envoyée sans rattachement n'est jamais une donnée perdue, juste un rattachement
    /// que le serveur complète lui-même dès que le boss du même run apparaît dans l'historique
    /// connu du compte, quel que soit le client (web ou overlay) qui l'a envoyé.
    pub dungeon_id: Option<i64>,
    /// Signature de contenu du combat REPRÉSENTATIF du run (voir `fight_signature`) — hachée en
    /// `dungeonRunKey` par `client_key(uid, Fight, signature)`, EXACTEMENT la même fonction que
    /// pour `clientKey` (miroir de `computeClientKey(uid, entry.kind, dungeonRunSignature)` du
    /// dépôt web ; l'ancienne file d'envoi, retirée le 2026-11-29, faisait le même calcul). Pour le combat
    /// REPRÉSENTATIF d'un run (celui qui contient le boss, qu'il ait ou non des siblings connus de
    /// la session), cette signature est TOUJOURS la sienne propre — d'où `dungeonRunKey` ==
    /// `clientKey` du combat de boss, sans aller-retour serveur pour l'obtenir. Pour un SIBLING
    /// (salle rattachée localement par `resolve_dungeon_assignment`), c'est la signature de CE
    /// représentant qui est propagée telle quelle (voir `build_fight_sync_event`), afin que tous
    /// les combats d'un même run partagent le même `dungeonRunKey` une fois hachés côté envoi.
    pub dungeon_run_signature: Option<String>,
    pub challenges_passed: i64,
    pub challenges_failed: i64,
    pub participants: Vec<FightParticipantPayload>,
    pub loot: Vec<FightLootPayload>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchasePayload {
    pub item_id: Option<i64>,
    pub item_name: Option<String>,
    pub quantity: i64,
    pub total_cost: i64,
    pub occurred_at: String,
    pub game_server: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TradeDirection {
    Acquired,
    Given,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeItemPayload {
    pub direction: TradeDirection,
    pub item_id: Option<i64>,
    pub item_name: Option<String>,
    pub quantity: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TradePayload {
    pub peer_name: String,
    pub self_name: String,
    pub occurred_at: String,
    pub kamas_acquired: i64,
    pub kamas_given: i64,
    pub game_server: Option<String>,
    pub items: Vec<TradeItemPayload>,
}

/// `item_id`/`item_name` mutuellement exclusifs — voir `FightLootPayload`. Pas de coût
/// contrairement à `PurchasePayload` : une extraction de pacte n'a pas de prix. Miroir de
/// `PactExtractionItemPayload` (`history-event.model.ts`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PactExtractionItemPayload {
    pub item_id: Option<i64>,
    pub item_name: Option<String>,
    pub quantity: i64,
}

/// Miroir de `PactExtractionPayload` (`history-event.model.ts`) : ni prix, ni combat d'origine —
/// juste un horodatage et une liste d'objets/quantités.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PactExtractionPayload {
    pub occurred_at: String,
    pub game_server: Option<String>,
    pub items: Vec<PactExtractionItemPayload>,
}

/// Une réussite de quête ou d'exploit : **une par personnage**, comme le jeu écrit une ligne
/// `! Achievement unlocked ! : <id>` par personnage. Propre à l'overlay (le site n'en avait pas).
///
/// `character` reste `None` tant que l'overlay ne sait pas qui a réussi ; le même événement
/// renvoyé plus tard avec le nom (même signature) le complète — voir
/// [`quest_signature`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestPayload {
    pub quest_id: i64,
    pub occurred_at: String,
    pub character: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum HistoryPayload {
    Fight(FightPayload),
    Purchase(PurchasePayload),
    Trade(TradePayload),
    PactExtraction(PactExtractionPayload),
    Quest(QuestPayload),
}

/// Un événement d'historique prêt à être enregistré par le thread Historique
/// (`overlay_history`). `id()` (`"{kind}:{signature}"`) le dédoublonne naturellement, comme
/// `HistoryEvent.id` en IndexedDB côté web.
#[derive(Debug, Clone)]
pub struct SyncEvent {
    pub kind: HistoryEventKind,
    pub signature: String,
    pub payload: HistoryPayload,
}

impl SyncEvent {
    pub fn id(&self) -> String {
        format!("{}:{}", self.kind.as_str(), self.signature)
    }
}

/// Miroir de `fightSignature` — heure de fin, id de combat du log, résultat, et **noms** des
/// participants triés (jamais leurs dégâts, révisables après coup par une réattribution manuelle
/// côté web — non applicable à l'overlay pour l'instant, mais la formule reste identique pour ne
/// jamais diverger le jour où elle le devient).
pub fn fight_signature(
    time: &str,
    fight_id: i64,
    won: bool,
    participants: &[(String, i64)],
) -> String {
    let mut names: Vec<String> = participants
        .iter()
        .map(|(name, instance_index)| format!("{}#{instance_index}", normalize(name)))
        .collect();
    names.sort();
    let result = if won { "won" } else { "lost" };
    format!("{time}|{fight_id}|{result}|{}", names.join(","))
}

/// Miroir de `purchaseSignature`.
pub fn purchase_signature(time: &str, item: &str, quantity: i64, total_cost: i64) -> String {
    format!("{time}|{}|{quantity}|{total_cost}", normalize(item))
}

/// Miroir de `pactExtractionSignature` : les objets/quantités normalisés puis triés, sans coût
/// (voir `PactExtractionPayload`) contrairement à `purchase_signature`.
pub fn pact_extraction_signature(time: &str, items: &[(String, i64)]) -> String {
    let mut parts: Vec<String> = items
        .iter()
        .map(|(name, quantity)| format!("{}x{quantity}", normalize(name)))
        .collect();
    parts.sort();
    format!("{time}|{}", parts.join(","))
}

/// Miroir de `tradeSignature`.
pub fn trade_signature(
    time: &str,
    peer_name: &str,
    self_name: &str,
    kamas_acquired: i64,
    kamas_given: i64,
    items: &[(TradeDirection, String, i64)],
) -> String {
    let mut parts: Vec<String> = items
        .iter()
        .map(|(direction, name, quantity)| {
            let dir = match direction {
                TradeDirection::Acquired => "acquired",
                TradeDirection::Given => "given",
            };
            format!("{dir}:{}x{quantity}", normalize(name))
        })
        .collect();
    parts.sort();
    format!(
        "{time}|{}|{}|{kamas_acquired}|{kamas_given}|{}",
        normalize(peer_name),
        normalize(self_name),
        parts.join(",")
    )
}

/// Signature d'une réussite de quête : la quête, l'instant (heure serveur du jeu) de la rafale et
/// le rang de la ligne dans la rafale — stable d'une relecture du log à l'autre.
pub fn quest_signature(quest_id: i64, occurred_at_ms: i64, ordinal: u32) -> String {
    format!("{quest_id}|{occurred_at_ms}|{ordinal}")
}

/// L'événement d'historique d'une réussite de quête.
pub fn quest_event(
    quest_id: i64,
    occurred_at_ms: i64,
    ordinal: u32,
    character: Option<String>,
) -> SyncEvent {
    SyncEvent {
        kind: HistoryEventKind::Quest,
        signature: quest_signature(quest_id, occurred_at_ms, ordinal),
        payload: HistoryPayload::Quest(QuestPayload {
            quest_id,
            occurred_at: crate::log_time::format_iso_utc(occurred_at_ms),
            character,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vecteurs de référence recalculés à la main depuis les formules TS (`fightSignature`/
    // `purchaseSignature`/`tradeSignature`, history-event.model.ts) — toute divergence future
    // d'une des deux implémentations casserait l'idempotence croisée web/overlay (§7 du plan,
    // « rejeu 10x ... y compris en alternant web et overlay »).

    #[test]
    fn fight_signature_matches_ts_formula() {
        let sig = fight_signature(
            "14:13:32,174",
            42,
            true,
            &[
                ("Bwork Mage".to_string(), 1),
                ("Chef Bandit ".to_string(), 0),
            ],
        );
        assert_eq!(sig, "14:13:32,174|42|won|bwork mage#1,chef bandit#0");
    }

    #[test]
    fn purchase_signature_matches_ts_formula() {
        let sig = purchase_signature("10:00:00,000", "  Eclat de Wakfu ", 3, 1500);
        assert_eq!(sig, "10:00:00,000|eclat de wakfu|3|1500");
    }

    /// Vecteur recalculé à la main depuis `pactExtractionSignature` (`history-event.model.ts`) :
    /// objets normalisés (`trim`+minuscules), formatés `nomxquantité`, puis triés — l'ordre de
    /// ramassage ne doit jamais changer la signature, sans quoi la même extraction réenvoyée par
    /// le web et par l'overlay produirait deux `clientKey` distincts (donc un doublon en base).
    #[test]
    fn pact_extraction_signature_matches_ts_formula() {
        let sig = pact_extraction_signature(
            "10:00:00,000",
            &[
                ("  Pierre de Vitesse ".to_string(), 2),
                ("Eclat de Wakfu".to_string(), 48),
            ],
        );
        assert_eq!(sig, "10:00:00,000|eclat de wakfux48,pierre de vitessex2");

        // Même lot, ordre de ramassage inverse : signature identique.
        let reversed = pact_extraction_signature(
            "10:00:00,000",
            &[
                ("Eclat de Wakfu".to_string(), 48),
                ("Pierre de Vitesse".to_string(), 2),
            ],
        );
        assert_eq!(sig, reversed);
    }

    #[test]
    fn trade_signature_matches_ts_formula() {
        let sig = trade_signature(
            "11:00:00,000",
            "Peer",
            "Self",
            100,
            0,
            &[
                (TradeDirection::Given, "Kwak".to_string(), 2),
                (TradeDirection::Acquired, "Bois".to_string(), 1),
            ],
        );
        assert_eq!(
            sig,
            "11:00:00,000|peer|self|100|0|acquired:boisx1,given:kwakx2"
        );
    }

    #[test]
    fn event_id_dedupes_by_kind_and_signature() {
        let event = SyncEvent {
            kind: HistoryEventKind::Purchase,
            signature: "sig".to_string(),
            payload: HistoryPayload::Purchase(PurchasePayload {
                item_id: None,
                item_name: Some("x".to_string()),
                quantity: 1,
                total_cost: 1,
                occurred_at: "2026-01-01T00:00:00.000Z".to_string(),
                game_server: None,
            }),
        };
        assert_eq!(event.id(), "purchase:sig");
    }
}
