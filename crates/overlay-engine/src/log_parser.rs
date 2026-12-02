//! Parseur de `wakfu.log` en Rust natif : lignes brutes → [`LogEntry`].
//!
//! Port fidèle du `LogParser` TypeScript que l'overlay exécutait sous QuickJS jusqu'au 2026-12-02 (vendu
//! depuis `wakfu-companion`, lui-même abandonné avec le site). Même découpage, mêmes règles de
//! rattachement aux combats, même déduplication : un test différentiel a vérifié
//! sur les logs de test que les deux implémentations produisaient exactement les mêmes entrées
//! avant le retrait du moteur JS.
//!
//! # Traduction des expressions régulières
//!
//! Les regex JS d'origine (sans drapeau `u`) ne se transcrivent pas telles quelles :
//!
//! - `\d` JS ne reconnaît que `[0-9]` (`\d` Rust : tous les chiffres Unicode) ;
//! - `\s` JS a sa propre classe ([`JS_WS`]) : elle compte `U+FEFF` et pas `U+0085` ;
//! - `.` JS exclut `\n`, `\r`, `U+2028` et `U+2029` ([`DOT`]) ;
//! - `\b` JS est ASCII : `PV\b(.*)$` devient une alternative explicite (fin, ou caractère hors
//!   `[A-Za-z0-9_]`) ;
//! - le lookahead de l'échange (`(?=le joueur .+? donne\s*:|$)`), que le moteur `regex` ne connaît
//!   pas, est émulé à la main dans [`LogParser::parse_trade_line`].
//!
//! # Écart connu avec le TS
//!
//! Un nombre fait uniquement d'espaces (`NUM` l'accepte) donnait `NaN` côté JS, puis une erreur de
//! désérialisation qui faisait perdre **tout le lot**. Ici, seule la ligne concernée est ignorée.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

use crate::model::{
    ChatChannel, ClientLifecycleEvent, DamageElement, FightResult, LogEntry, TradeItem, TradeSide,
};

/// Classe `\s` de JavaScript.
const JS_WS: &str = r"[\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]";
/// Classe `.` de JavaScript (sans drapeau `s`).
const DOT: &str = r"[^\n\r\x{2028}\x{2029}]";
/// Nombre à la française : chiffres et séparateurs de milliers.
const NUM: &str = r"[0-9 \x{A0}\x{202F}]+";
/// Caractère qui suit un `\b` JS après une lettre : ni mot ASCII, ni fin de ligne.
const AFTER_WORD: &str = r"[^A-Za-z0-9_\n\r\x{2028}\x{2029}]";

/// Compile un motif écrit avec les marqueurs `%S` (`\s` JS), `%D` (`.` JS), `%N` (nombre) et
/// `%W` (caractère après un `\b`).
fn re(pattern: &str) -> Regex {
    let expanded = pattern
        .replace("%S", JS_WS)
        .replace("%D", DOT)
        .replace("%N", NUM)
        .replace("%W", AFTER_WORD);
    Regex::new(&expanded).expect("motif du parseur invalide")
}

macro_rules! regex {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| re($pattern));
    };
}

regex!(
    HEADER_RE,
    r"^%S*(INFO|WARN|ERROR)%S+([0-9]{2}:[0-9]{2}:[0-9]{2},[0-9]{3})%S+\[[^\]]*\]%S+\([^)]*\)%S+-%S+(%D*)$"
);
regex!(BRACKET_RE, r"^\[([^\]]+)\] ?(%D*)$");
regex!(CHAT_CONTENT_RE, r"^(%D+?) : (%D*)$");
regex!(KAMA_GAIN_RE, r"^Vous avez gagné (%N) kamas\.?$");
regex!(KAMA_LOSS_RE, r"^Vous avez perdu (%N) kamas\.?$");
regex!(RAMASSE_RE, r"^Vous avez ramassé (%N)x (%D+?)%S*\.?$");
regex!(ITEM_LOSS_RE, r"^Vous avez perdu (%N)x (%D+?)%S*\.?$");
regex!(
    CHALLENGE_SUCCESS_RE,
    r#"^Le challenge "(%D+?)" est réussi\.?$"#
);
regex!(CHALLENGE_FAIL_RE, r#"^Le challenge "(%D+?)" a échoué\.?$"#);
regex!(XP_RE, r"^(%D+?) : \+(%N) points d'XP\.");
regex!(SPELL_CAST_RE, r"^(%D+?) lance le sort (%D+)$");
regex!(CRITICAL_SUFFIX_RE, r"^(%D*) \(Critiques\)$");
regex!(KO_RE, r"^(%D+?) est KO !$");
regex!(HORS_COMBAT_RE, r"^(%D+?) est hors-combat !$");
regex!(DISAPPEAR_RE, r"^(%D+?): disparaît$");
regex!(
    SUMMON_ANNOUNCE_RE,
    r"^(%D+?): Invoque (?:un\(e\) (%D+?)|une créature du %D+?)%S*$"
);
regex!(
    INVOCATION_INSTANTIATED_RE,
    r"^(?:Instanciation d'une nouvelle invocation avec un id de|New summon with id) -?[0-9]+$"
);
regex!(TRANSFORM_RE, r"^(%D+?): transformée? en (%D+?)%S*!?$");
regex!(DEFEAT_MARKER_RE, r"^Vous avez été vaincu\(e\) !$");
regex!(
    TURN_ENDED_RE,
    r"^([0-9]+) secondes? reportées? pour le tour suivant\.?$"
);
regex!(
    OCCUPATION_RE,
    r"^Lancement de l'occupation pour le joueur (%D+)$"
);
regex!(FIGHT_END_RE, r"^\[FIGHT\] End fight with id (-?[0-9]+)$");
regex!(
    MARKET_OCCUPATION_START_RE,
    r"^Lancement de l'occupation MARKET sur la board(?:$|[^A-Za-z0-9_])"
);
regex!(
    MARKET_OCCUPATION_END_RE,
    r"^On (?:arrête|annule) l'occupation MARKET sur la board(?:$|[^A-Za-z0-9_])"
);
regex!(
    WALKON_RE,
    r"^Action \[WALKON\] performed on interactive element : [0-9]+$"
);
regex!(
    CLIENT_BUILD_DATE_RE,
    r"^[0-9]+(?:\.[0-9]+)* \(build -?[0-9]+ \[([0-9]{4})-([0-9]{2})-([0-9]{2}) @ ([0-9]{2})H([0-9]{2})min([0-9]{2})\]\)%S*$"
);
regex!(
    FIGHTER_JOIN_RE,
    r"^fightId=(-?[0-9]+) (%D+?) breed : ([0-9]+) \[(-?[0-9]+)\] isControlledByAI=(true|false) obstacleId : (-?[0-9]+) join the fight"
);
regex!(DAMAGE_RE, r"^(%D+?): ([+-])(%N) PV((?:%W%D*)?)$");
regex!(ARMOR_RE, r"^(%D+?): ([+-]?)(%N) Armure((?:%W%D*)?)$");
regex!(TAG_RE, r"\(([^)]+)\)");
regex!(
    STATUS_EFFECT_RE,
    r"^(%D+?): (%D+?) \((?:Niv\. %N|\+%N Niv\.)\)$"
);
regex!(
    STATUS_REMOVE_RE,
    r"^(%D+?): n'est plus sous l'emprise de '(%D+?)'\.?$"
);
// `le joueur (.+?) donne\s*:\s*(\d+)\s*K\s*;\s*(.*?)(?=le joueur .+? donne\s*:|$)`, sans le
// troisième groupe ni le lookahead (voir `parse_trade_line`).
regex!(
    TRADE_DONNE_PREFIX_RE,
    r"le joueur (%D+?) donne%S*:%S*([0-9]+)%S*K%S*;%S*"
);
regex!(TRADE_NEXT_SIDE_RE, r"le joueur %D+? donne%S*:");
regex!(TRADE_REFID_RE, r"\(refId=-?[0-9]+\)");
regex!(TRADE_ITEM_RE, r"([0-9]+)%S*x%S*((?s:.)+)$");

const SUMMON_JOIN_WINDOW_MS: i64 = 500;
const ANNOUNCE_TO_INSTANTIATION_WINDOW_MS: i64 = 50;
const MAX_PENDING_PARTS: usize = 200;
const MAX_PENDING_CHARS: usize = 32 * 1024;
const DEDUPE_WINDOW_MS: i64 = 1000;
const SPELL_CAST_DEDUPE_WINDOW_MS: i64 = 600;
const MAX_SIGNATURES_BEFORE_PRUNE: usize = 500;

const COMBAT_START_MARKER: &str = "CREATION DU COMBAT";
const CLIENT_SHUTDOWN_MARKER: &str = "Stopping cFC...";
const CLIENT_STARTUP_MARKER: &str = "Starting cFC...";
const IGNORED_TAG: &str = "Parade !";
const SELF_INFLICTED_DAMAGE_TAGS: &[&str] = &["retour de flamme"];

/// Mécanique « Protection pourpre » du boss Ignemikhal : tout dégât infligé à un monstre protégé
/// est aussi infligé au boss, sous le tag `(Protection pourpre)`. La résolution générique
/// créditait le porteur du statut, donc un ennemi — voir `resolve_ignemikhal`.
const IGNEMIKHAL: &str = "ignemikhal";
const PROTECTION_POURPRE: &str = "protection pourpre";

fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// `String.prototype.trim` (la classe d'espaces de JS diffère de celle de `str::trim`).
fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_whitespace)
}

/// `String.prototype.length` : longueur en unités UTF-16.
fn len16(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

fn normalize_name(name: &str) -> String {
    js_trim(name).to_lowercase()
}

/// `parseInt(raw.replace(/\D/g, ''), 10)` ; `None` là où JS donnait `NaN`.
fn parse_french_number(raw: &str) -> Option<i64> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn parse_int(raw: &str) -> i64 {
    raw.parse().unwrap_or(0)
}

/// `HH:MM:SS,mmm` → millisecondes depuis minuit ; 0 si le format n'est pas reconnu.
fn time_to_ms(time: &str) -> i64 {
    let b = time.as_bytes();
    let digits = |range: std::ops::Range<usize>| -> Option<i64> {
        let part = b.get(range)?;
        if part.iter().all(u8::is_ascii_digit) {
            Some(part.iter().fold(0, |acc, d| acc * 10 + i64::from(d - b'0')))
        } else {
            None
        }
    };
    if b.len() != 12 || b[2] != b':' || b[5] != b':' || b[8] != b',' {
        return 0;
    }
    match (digits(0..2), digits(3..5), digits(6..8), digits(9..12)) {
        (Some(h), Some(m), Some(s), Some(ms)) => ((h * 60 + m) * 60 + s) * 1000 + ms,
        _ => 0,
    }
}

fn damage_element(tag: &str) -> Option<DamageElement> {
    Some(match tag {
        "Neutre" => DamageElement::Neutre,
        "Terre" => DamageElement::Terre,
        "Feu" => DamageElement::Feu,
        "Eau" => DamageElement::Eau,
        "Air" => DamageElement::Air,
        "Lumière" => DamageElement::Lumiere,
        "Stasis" => DamageElement::Stasis,
        _ => return None,
    })
}

fn resolve_chat_channel(category: &str) -> Option<(ChatChannel, &'static str)> {
    Some(match category {
        "Proximité" => (ChatChannel::Proximite, "Proximité"),
        "Guilde" => (ChatChannel::Guilde, "Guilde"),
        "Commerce" => (ChatChannel::Commerce, "Commerce"),
        "Groupe" | "Équipe" => (ChatChannel::Groupe, "Groupe"),
        c if c.starts_with("Recrutement") => (ChatChannel::Recrutement, "Recrutement"),
        c if c.starts_with("Communauté") => (ChatChannel::Communaute, "Communauté"),
        _ => return None,
    })
}

fn self_inflicted_damage_tag(tail: &str) -> Option<String> {
    TAG_RE.captures_iter(tail).find_map(|caps| {
        let tag = js_trim(&caps[1]);
        SELF_INFLICTED_DAMAGE_TAGS
            .contains(&tag.to_lowercase().as_str())
            .then(|| tag.to_string())
    })
}

/// Invocation en attente de son combattant (`[_FL_] … join the fight`).
struct PendingSummon {
    caster: String,
    time_ms: i64,
    /// Repli « instanciation sans annonce » : lanceur du dernier sort, moins fiable.
    fallback: bool,
    expected_name: Option<String>,
}

/// État de parsing propre à un combat (clé `None` : lignes qu'aucun combat ne réclame).
#[derive(Default)]
struct FightParseState {
    /// `(lanceur, sort)` du dernier sort.
    last_cast: Option<(String, String)>,
    /// `(attaquant, cible)` du dernier dégât.
    last_damage: Option<(String, String)>,
    /// Statut (minuscules) → porteurs `(porteur, poseur)`, dans l'ordre d'application.
    effect_owners: HashMap<String, Vec<(String, String)>>,
    spell_casters: HashMap<String, String>,
    summon_owners: HashMap<String, String>,
    pending_summon_casters: Vec<PendingSummon>,
    seen_fighter_ids: HashSet<i64>,
    /// -1 : aucune action encore (voir `most_recently_active_fight`).
    last_action_ms: Option<i64>,
    ignemikhal_active: bool,
    monster_names: HashSet<String>,
    player_names: HashSet<String>,
    ko_players: HashSet<String>,
}

impl FightParseState {
    fn last_action_ms(&self) -> i64 {
        self.last_action_ms.unwrap_or(-1)
    }

    /// Remonte la chaîne des invocateurs jusqu'à sa racine (cycles tolérés).
    fn summon_root_owner(&self, name: &str) -> Option<String> {
        let mut owner = self.summon_owners.get(name)?;
        let mut visited: HashSet<&str> = HashSet::from([name]);
        while !visited.contains(owner.as_str()) {
            visited.insert(owner);
            match self.summon_owners.get(owner) {
                Some(next) => owner = next,
                None => break,
            }
        }
        Some(owner.clone())
    }

    fn resolve_effect_owner(
        &self,
        effect_key: &str,
        target: &str,
        credit_carrier: bool,
    ) -> Option<String> {
        let carriers = self.effect_owners.get(effect_key)?;
        if let Some((_, applier)) = carriers.iter().find(|(carrier, _)| carrier == target) {
            return Some(applier.clone());
        }
        let (carrier, applier) = carriers.last()?;
        if !credit_carrier {
            return Some(applier.clone());
        }
        let monsters = &self.monster_names;
        if monsters.contains(carrier) && monsters.contains(target) && !monsters.contains(applier) {
            return Some(applier.clone());
        }
        Some(carrier.clone())
    }

    /// Attribution imposée par la mécanique d'Ignemikhal, si elle s'applique à ce dégât.
    fn resolve_ignemikhal(&self, target: &str, effect_tag: &str) -> Option<(String, String)> {
        if normalize_name(effect_tag) != PROTECTION_POURPRE || normalize_name(target) != IGNEMIKHAL
        {
            return None;
        }
        let is_monster = |name: &str| self.monster_names.contains(name);
        if let Some((caster, _)) = self.last_cast.as_ref().filter(|(c, _)| !is_monster(c)) {
            return Some((caster.clone(), effect_tag.to_string()));
        }
        self.last_damage
            .as_ref()
            .filter(|(attacker, damaged)| is_monster(attacker) && !is_monster(damaged))
            .map(|(_, damaged)| (damaged.clone(), effect_tag.to_string()))
    }

    /// Attaquant, sort et élément d'une ligne de PV/armure, d'après ses tags `(…)`.
    fn resolve_effect_tail(
        &self,
        target: &str,
        tail: &str,
        self_fallback: bool,
        riposte_fallback: bool,
        combat_mechanics: bool,
    ) -> (String, String, DamageElement) {
        let mut element = DamageElement::Inconnu;
        let mut effect_tag: Option<&str> = None;
        for caps in TAG_RE.captures_iter(tail) {
            let tag = caps.get(1).map_or("", |m| m.as_str());
            if let Some(found) = damage_element(tag) {
                if element == DamageElement::Inconnu {
                    element = found;
                }
            } else if tag != IGNORED_TAG {
                effect_tag = Some(tag);
            }
        }
        let mut attacker = match &self.last_cast {
            Some((caster, _)) => caster.clone(),
            None if self_fallback => target.to_string(),
            None => "Inconnu".to_string(),
        };
        let mut spell = self
            .last_cast
            .as_ref()
            .map_or_else(|| "Autre".to_string(), |(_, spell)| spell.clone());
        let mechanic = match effect_tag {
            Some(tag) if combat_mechanics && self.ignemikhal_active => {
                self.resolve_ignemikhal(target, tag)
            }
            _ => None,
        };
        if let Some((by, with)) = mechanic {
            attacker = by;
            spell = with;
        } else if let Some(tag) = effect_tag {
            let key = tag.to_lowercase();
            if let Some(owner) = self.resolve_effect_owner(&key, target, riposte_fallback) {
                attacker = owner;
            } else if riposte_fallback {
                if let Some(caster) = self.spell_casters.get(&key) {
                    attacker = caster.clone();
                } else if let Some((_, last_target)) =
                    self.last_damage.as_ref().filter(|(a, _)| a == target)
                {
                    attacker = last_target.clone();
                }
            } else {
                attacker = target.to_string();
            }
            spell = tag.to_string();
        }
        if let Some(root) = self.summon_root_owner(&attacker) {
            spell = attacker;
            attacker = root;
        }
        (attacker, spell, element)
    }
}

/// Enregistrement en cours d'assemblage : un en-tête `INFO` et ses lignes de continuation.
struct PendingRecord {
    time: String,
    /// Parties déjà jointes par une espace (`parts.join(' ')` du TS).
    text: String,
    parts: usize,
    chars: usize,
}

/// Rappel « ce nom est-il un vrai monstre du catalogue ? » (voir `parse_fighter_join`).
pub type KnownMonsterFn = Box<dyn Fn(&str) -> bool + Send + Sync>;

/// Parseur ligne à ligne de `wakfu.log`, avec son état de combat.
pub struct LogParser {
    /// Protège un vrai monstre qui se révèle en cours de combat (mimique, brèche) contre le repli
    /// « invocation sans annonce », qui lui attribuerait à tort un invocateur.
    is_known_monster_name: KnownMonsterFn,
    fight_states: HashMap<Option<i64>, FightParseState>,
    /// Nom → combats où il figure, dans l'ordre d'arrivée (l'ordre départage les égalités).
    name_to_fight_ids: HashMap<String, Vec<i64>>,
    fight_member_names: HashMap<i64, HashSet<String>>,
    fight_lost_flags: HashSet<i64>,
    current_fight_id: Option<i64>,
    pending: Option<PendingRecord>,
    recent_signatures: HashMap<String, i64>,
}

impl LogParser {
    pub fn new(is_known_monster_name: KnownMonsterFn) -> Self {
        Self {
            is_known_monster_name,
            fight_states: HashMap::new(),
            name_to_fight_ids: HashMap::new(),
            fight_member_names: HashMap::new(),
            fight_lost_flags: HashSet::new(),
            current_fight_id: None,
            pending: None,
            recent_signatures: HashMap::new(),
        }
    }

    /// Analyse une ligne brute. Une entrée n'est émise qu'à l'en-tête SUIVANT (ou à
    /// [`flush`](Self::flush)) : un enregistrement peut courir sur plusieurs lignes.
    pub fn parse_line(&mut self, raw_line: &str) -> Option<LogEntry> {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if js_trim(line).is_empty() {
            return None;
        }
        if let Some(header) = HEADER_RE.captures(line) {
            let flushed = self.flush_pending();
            let first_part = &header[3];
            self.pending = (&header[1] == "INFO").then(|| PendingRecord {
                time: header[2].to_string(),
                text: first_part.to_string(),
                parts: 1,
                chars: len16(first_part),
            });
            return flushed;
        }
        if let Some(pending) = &mut self.pending {
            let part = js_trim(line);
            let part_len = len16(part);
            if pending.parts >= MAX_PENDING_PARTS || pending.chars + part_len > MAX_PENDING_CHARS {
                self.pending = None;
                return None;
            }
            pending.text.push(' ');
            pending.text.push_str(part);
            pending.parts += 1;
            pending.chars += part_len;
        }
        None
    }

    /// Vide l'enregistrement en attente — à appeler après chaque lot de lignes.
    pub fn flush(&mut self) -> Option<LogEntry> {
        self.flush_pending()
    }

    /// Oublie tout (reconnexion, rotation du log).
    pub fn reset(&mut self) {
        self.fight_states.clear();
        self.name_to_fight_ids.clear();
        self.fight_member_names.clear();
        self.fight_lost_flags.clear();
        self.current_fight_id = None;
        self.pending = None;
        self.recent_signatures.clear();
    }

    /// Oublie un combat qui n'aura jamais son `[FIGHT] End fight` (client fermé en plein combat).
    pub fn close_fight(&mut self, fight_id: i64) {
        self.forget_fight(fight_id);
    }

    fn flush_pending(&mut self) -> Option<LogEntry> {
        let PendingRecord { time, text, .. } = self.pending.take()?;
        let content = js_trim(&text);
        if content.is_empty() {
            return None;
        }
        let entry = self.parse_content(time, content)?;
        (!self.is_duplicate(&entry)).then_some(entry)
    }

    fn parse_content(&mut self, time: String, content: &str) -> Option<LogEntry> {
        if let Some(caps) = FIGHT_END_RE.captures(content) {
            let fight_id = parse_int(&caps[1]);
            let all_players_ko = self.fight_states.get(&Some(fight_id)).is_some_and(|state| {
                !state.player_names.is_empty()
                    && state
                        .player_names
                        .iter()
                        .all(|n| state.ko_players.contains(n))
            });
            let lost = self.fight_lost_flags.contains(&fight_id) || all_players_ko;
            self.forget_fight(fight_id);
            let result = if lost {
                FightResult::Lost
            } else {
                FightResult::Won
            };
            return Some(LogEntry::CombatEnd {
                time,
                fight_id,
                result,
            });
        }
        match content {
            COMBAT_START_MARKER => return Some(LogEntry::CombatStart { time }),
            CLIENT_SHUTDOWN_MARKER => {
                return Some(LogEntry::ClientLifecycle {
                    time,
                    event: ClientLifecycleEvent::Shutdown,
                });
            }
            CLIENT_STARTUP_MARKER => {
                return Some(LogEntry::ClientLifecycle {
                    time,
                    event: ClientLifecycleEvent::Startup,
                });
            }
            _ => {}
        }
        if MARKET_OCCUPATION_START_RE.is_match(content) {
            return Some(LogEntry::MarketOccupation { time, active: true });
        }
        if MARKET_OCCUPATION_END_RE.is_match(content) {
            return Some(LogEntry::MarketOccupation {
                time,
                active: false,
            });
        }
        if WALKON_RE.is_match(content) {
            return Some(LogEntry::InteractiveWalkon { time });
        }
        if INVOCATION_INSTANTIATED_RE.is_match(content) {
            let fight_id = self.resolve_current_fight_id();
            let now_ms = time_to_ms(&time);
            let state = self.fight_states.entry(fight_id).or_default();
            let just_announced = state
                .pending_summon_casters
                .last()
                .is_some_and(|p| now_ms - p.time_ms <= ANNOUNCE_TO_INSTANTIATION_WINDOW_MS);
            if let (false, Some((caster, _))) = (just_announced, &state.last_cast) {
                let caster = caster.clone();
                state.pending_summon_casters.push(PendingSummon {
                    caster,
                    time_ms: now_ms,
                    fallback: true,
                    expected_name: None,
                });
            }
            return None;
        }
        if let Some(caps) = CLIENT_BUILD_DATE_RE.captures(content) {
            return Some(LogEntry::LogDateAnchor {
                year: parse_int(&caps[1]),
                month: parse_int(&caps[2]),
                day: parse_int(&caps[3]),
                time,
            });
        }
        let bracket = BRACKET_RE.captures(content)?;
        let category = bracket.get(1).map_or("", |m| m.as_str());
        let bracket_content = js_trim(bracket.get(2).map_or("", |m| m.as_str()));
        if let Some((channel, channel_label)) = resolve_chat_channel(category) {
            let chat = CHAT_CONTENT_RE.captures(bracket_content)?;
            return Some(LogEntry::Chat {
                time,
                channel,
                channel_label: channel_label.to_string(),
                author: js_trim(&chat[1]).to_string(),
                message: js_trim(&chat[2]).to_string(),
            });
        }
        match category {
            "Information (jeu)" => self.parse_game_line(time, bracket_content),
            "Information (combat)" => self.parse_combat_line(time, bracket_content),
            "_FL_" => self.parse_fighter_join(time, bracket_content),
            "DEATH" => {
                let occupation = OCCUPATION_RE.captures(bracket_content)?;
                let fight_id = self.resolve_fight_id_for_occupation(js_trim(&occupation[1]));
                if let Some(id) = fight_id {
                    self.fight_lost_flags.insert(id);
                }
                Some(LogEntry::CombatDefeatMarker { time, fight_id })
            }
            "Trade" => Self::parse_trade_line(bracket_content, time),
            _ => None,
        }
    }

    /// Émulation de `TRADE_DONNE_RE` (drapeau `g`) : le troisième groupe `(.*?)` s'arrête au
    /// premier endroit d'où `le joueur .+? donne\s*:` reprend, sinon court jusqu'à la fin.
    fn parse_trade_line(content: &str, time: String) -> Option<LogEntry> {
        let mut sides: Vec<TradeSide> = Vec::new();
        let mut pos = 0;
        while let Some(caps) = TRADE_DONNE_PREFIX_RE.captures_at(content, pos) {
            let whole = caps.get(0).expect("groupe 0");
            let items_start = whole.end();
            // `(.*?)` ne franchit pas une fin de ligne : la suite doit tenir avant elle.
            let line_end = content[items_start..]
                .find(['\n', '\r', '\u{2028}', '\u{2029}'])
                .map_or(content.len(), |i| items_start + i);
            let items_end = match TRADE_NEXT_SIDE_RE.find_at(content, items_start) {
                Some(next) if next.start() <= line_end => next.start(),
                _ if line_end == content.len() => line_end,
                // Le lookahead n'aboutit nulle part : JS essaierait d'autres découpages du nom,
                // cas qu'aucun log réel ne produit (les lignes sont déjà jointes par des espaces).
                _ => break,
            };
            let player_name = js_trim(&caps[1]).to_string();
            let kamas = parse_int(&caps[2]);
            let items_text = &content[items_start..items_end];
            let mut items = Vec::new();
            let mut segment_start = 0;
            for ref_id in TRADE_REFID_RE.find_iter(items_text) {
                let segment = js_trim(&items_text[segment_start..ref_id.start()]);
                segment_start = ref_id.end();
                if let Some(item) = TRADE_ITEM_RE.captures(segment) {
                    items.push(TradeItem {
                        quantity: parse_int(&item[1]),
                        name: js_trim(&item[2]).to_string(),
                    });
                }
            }
            sides.push(TradeSide {
                player_name,
                items,
                kamas,
            });
            // Une correspondance ne peut pas être vide (elle contient « le joueur »).
            pos = items_end;
        }
        let sides: [TradeSide; 2] = sides.try_into().ok()?;
        Some(LogEntry::TradeCompleted { time, sides })
    }

    fn parse_fighter_join(&mut self, time: String, content: &str) -> Option<LogEntry> {
        let join = FIGHTER_JOIN_RE.captures(content)?;
        let fight_id = parse_int(&join[1]);
        let name = js_trim(&join[2]).to_string();
        let breed = parse_int(&join[3]);
        let fighter_id = parse_int(&join[4]);
        let is_controlled_by_ai = &join[5] == "true";
        let join_time_ms = time_to_ms(&time);

        let is_known_monster_name = &self.is_known_monster_name;
        let state = self.fight_states.entry(Some(fight_id)).or_default();
        let is_new_fighter = state.seen_fighter_ids.insert(fighter_id);
        if normalize_name(&name) == IGNEMIKHAL {
            state.ignemikhal_active = true;
        }
        let expired = state
            .pending_summon_casters
            .iter()
            .take_while(|p| join_time_ms - p.time_ms > SUMMON_JOIN_WINDOW_MS)
            .count();
        state.pending_summon_casters.drain(..expired);

        let mut summoned_by = state.summon_owners.get(&name).cloned();
        if summoned_by.is_none() && is_new_fighter && !state.pending_summon_casters.is_empty() {
            let lower = name.to_lowercase();
            let found = state.pending_summon_casters.iter().position(|p| {
                p.expected_name
                    .as_ref()
                    .is_none_or(|expected| expected.to_lowercase() == lower)
            });
            if let Some(index) = found {
                let pending = state.pending_summon_casters.remove(index);
                let unreliable_fallback_on_real_monster =
                    pending.fallback && is_known_monster_name(&name);
                if !unreliable_fallback_on_real_monster {
                    state
                        .summon_owners
                        .insert(name.clone(), pending.caster.clone());
                    summoned_by = Some(pending.caster);
                }
            }
        }
        if summoned_by.is_none() {
            if is_controlled_by_ai {
                state.monster_names.insert(name.clone());
            } else {
                state.player_names.insert(name.clone());
            }
        }
        let ids = self.name_to_fight_ids.entry(name.clone()).or_default();
        if !ids.contains(&fight_id) {
            ids.push(fight_id);
        }
        self.fight_member_names
            .entry(fight_id)
            .or_default()
            .insert(name.clone());
        self.current_fight_id = Some(fight_id);
        Some(LogEntry::FighterJoined {
            time,
            fight_id,
            name,
            breed,
            fighter_id,
            is_controlled_by_ai,
            summoned_by,
        })
    }

    fn forget_fight(&mut self, fight_id: i64) {
        if let Some(members) = self.fight_member_names.remove(&fight_id) {
            for name in members {
                if let Some(ids) = self.name_to_fight_ids.get_mut(&name) {
                    ids.retain(|&id| id != fight_id);
                    if ids.is_empty() {
                        self.name_to_fight_ids.remove(&name);
                    }
                }
            }
        }
        self.fight_lost_flags.remove(&fight_id);
        self.fight_states.remove(&Some(fight_id));
        if self.current_fight_id == Some(fight_id) {
            self.current_fight_id = None;
        }
    }

    fn state_mut(&mut self, fight_id: Option<i64>) -> &mut FightParseState {
        self.fight_states.entry(fight_id).or_default()
    }

    fn resolve_fight_id_for_name(&mut self, name: &str) -> Option<i64> {
        let preferred = match self.name_to_fight_ids.get(name).map(Vec::as_slice) {
            Some(&[only]) => Some(only),
            Some(ids) if ids.len() > 1 => self.most_recently_active_fight(ids),
            _ => None,
        };
        if preferred.is_some() {
            self.current_fight_id = preferred;
            return preferred;
        }
        self.resolve_current_fight_id()
    }

    fn most_recently_active_fight(&self, ids: &[i64]) -> Option<i64> {
        let mut best = None;
        let mut best_ms = -1;
        for &id in ids {
            let ms = self
                .fight_states
                .get(&Some(id))
                .map_or(-1, FightParseState::last_action_ms);
            if ms > best_ms || (ms == best_ms && ms >= 0 && Some(id) == self.current_fight_id) {
                best = Some(id);
                best_ms = ms;
            }
        }
        if best_ms >= 0 {
            best
        } else {
            None
        }
    }

    /// Combat du joueur nommé par `[DEATH] Lancement de l'occupation pour le joueur …` (le nom
    /// peut être suivi d'autres mots) ; combat courant si plusieurs combats correspondent.
    fn resolve_fight_id_for_occupation(&mut self, raw_name: &str) -> Option<i64> {
        let mut resolved = None;
        let mut ambiguous = false;
        for (name, ids) in &self.name_to_fight_ids {
            let matches = raw_name == name
                || raw_name
                    .strip_prefix(name.as_str())
                    .is_some_and(|rest| rest.starts_with(' '));
            if !matches {
                continue;
            }
            for &id in ids {
                if resolved.is_some_and(|r| r != id) {
                    ambiguous = true;
                }
                resolved = Some(id);
            }
        }
        if ambiguous || resolved.is_none() {
            return self.resolve_current_fight_id();
        }
        resolved
    }

    fn resolve_current_fight_id(&mut self) -> Option<i64> {
        if let Some(id) = self
            .current_fight_id
            .filter(|id| self.fight_member_names.contains_key(id))
        {
            return Some(id);
        }
        if self.fight_member_names.len() == 1 {
            let only = self.fight_member_names.keys().next().copied();
            self.current_fight_id = only;
            return only;
        }
        None
    }

    fn parse_game_line(&mut self, time: String, content: &str) -> Option<LogEntry> {
        if let Some(caps) = KAMA_GAIN_RE.captures(content) {
            let amount = parse_french_number(&caps[1])?;
            let fight_id = self.resolve_current_fight_id();
            return Some(LogEntry::KamaGain {
                time,
                amount,
                fight_id,
            });
        }
        if let Some(caps) = KAMA_LOSS_RE.captures(content) {
            let amount = parse_french_number(&caps[1])?;
            return Some(LogEntry::KamaLoss { time, amount });
        }
        if let Some(caps) = ITEM_LOSS_RE.captures(content) {
            return Some(LogEntry::ItemLoss {
                time,
                item: js_trim(&caps[2]).to_string(),
                quantity: parse_french_number(&caps[1])?,
            });
        }
        if let Some(caps) = RAMASSE_RE.captures(content) {
            let quantity = parse_french_number(&caps[1])?;
            return Some(LogEntry::Loot {
                time,
                item: js_trim(&caps[2]).to_string(),
                quantity,
                fight_id: self.resolve_current_fight_id(),
            });
        }
        let (caps, success) = match CHALLENGE_SUCCESS_RE.captures(content) {
            Some(caps) => (caps, true),
            None => (CHALLENGE_FAIL_RE.captures(content)?, false),
        };
        Some(LogEntry::ChallengeResult {
            time,
            name: js_trim(&caps[1]).to_string(),
            success,
            fight_id: self.resolve_current_fight_id(),
        })
    }

    fn parse_combat_line(&mut self, time: String, content: &str) -> Option<LogEntry> {
        if DEFEAT_MARKER_RE.is_match(content) {
            let fight_id = self.resolve_current_fight_id();
            return Some(LogEntry::CombatDefeatMarker { time, fight_id });
        }
        if let Some(caps) = TURN_ENDED_RE.captures(content) {
            return Some(LogEntry::TurnEnded {
                carried_seconds: parse_int(&caps[1]),
                fight_id: self.resolve_current_fight_id(),
                time,
            });
        }
        if let Some(caps) = KO_RE
            .captures(content)
            .or_else(|| HORS_COMBAT_RE.captures(content))
        {
            let name = js_trim(&caps[1]).to_string();
            let fight_id = self.resolve_fight_id_for_name(&name);
            if let Some(state) = self.fight_states.get_mut(&fight_id) {
                if state.player_names.contains(&name) {
                    state.ko_players.insert(name.clone());
                }
            }
            return Some(LogEntry::EnemyDefeated {
                time,
                name,
                fight_id,
            });
        }
        if let Some(caps) = DISAPPEAR_RE.captures(content) {
            let name = js_trim(&caps[1]).to_string();
            let fight_id = self.resolve_fight_id_for_name(&name);
            return Some(LogEntry::EnemyFled {
                time,
                name,
                fight_id,
            });
        }
        if let Some(caps) = SUMMON_ANNOUNCE_RE.captures(content) {
            let caster = js_trim(&caps[1]).to_string();
            let expected_name = caps.get(2).map(|m| js_trim(m.as_str()).to_string());
            let fight_id = self.resolve_fight_id_for_name(&caster);
            let time_ms = time_to_ms(&time);
            self.state_mut(fight_id)
                .pending_summon_casters
                .push(PendingSummon {
                    caster,
                    time_ms,
                    fallback: false,
                    expected_name,
                });
            return None;
        }
        if let Some(caps) = TRANSFORM_RE.captures(content) {
            let from = js_trim(&caps[1]);
            let to = js_trim(&caps[2]);
            let fight_id = self.resolve_fight_id_for_name(from);
            let state = self.state_mut(fight_id);
            if let Some(owner) = state.summon_root_owner(from) {
                state.summon_owners.insert(to.to_string(), owner);
            }
            return None;
        }
        if let Some(caps) = SPELL_CAST_RE.captures(content) {
            let caster = js_trim(&caps[1]).to_string();
            let mut spell = js_trim(&caps[2]).to_string();
            let mut critical = false;
            if let Some(crit) = CRITICAL_SUFFIX_RE.captures(&spell) {
                spell = js_trim(&crit[1]).to_string();
                critical = true;
            }
            let fight_id = self.resolve_fight_id_for_name(&caster);
            let time_ms = time_to_ms(&time);
            let state = self.state_mut(fight_id);
            state.ko_players.remove(&caster);
            state.last_cast = Some((caster.clone(), spell.clone()));
            state.last_action_ms = Some(time_ms);
            state
                .spell_casters
                .insert(spell.to_lowercase(), caster.clone());
            return Some(LogEntry::SpellCast {
                time,
                caster,
                spell,
                critical,
                fight_id,
            });
        }
        if let Some(caps) = STATUS_REMOVE_RE.captures(content) {
            let carrier = js_trim(&caps[1]);
            let fight_id = self.resolve_fight_id_for_name(carrier);
            let effect_key = js_trim(&caps[2]).to_lowercase();
            let effect_owners = &mut self.state_mut(fight_id).effect_owners;
            if let Some(carriers) = effect_owners.get_mut(&effect_key) {
                carriers.retain(|(name, _)| name != carrier);
                if carriers.is_empty() {
                    effect_owners.remove(&effect_key);
                }
            }
            return None;
        }
        if let Some(caps) = STATUS_EFFECT_RE.captures(content) {
            let carrier = js_trim(&caps[1]);
            let effect_key = js_trim(&caps[2]).to_lowercase();
            let fight_id = self.resolve_fight_id_for_name(carrier);
            let state = self.state_mut(fight_id);
            let applier = state
                .last_cast
                .as_ref()
                .map_or(carrier, |(caster, _)| caster.as_str())
                .to_string();
            let carriers = state.effect_owners.entry(effect_key).or_default();
            // Réinsertion : ce porteur devient le plus récent.
            carriers.retain(|(name, _)| name != carrier);
            carriers.push((carrier.to_string(), applier));
            return None;
        }
        if let Some(caps) = XP_RE.captures(content) {
            let character = js_trim(&caps[1]).to_string();
            let amount = parse_french_number(&caps[2])?;
            let fight_id = self.resolve_fight_id_for_name(&character);
            return Some(LogEntry::XpGain {
                time,
                character,
                amount,
                fight_id,
            });
        }
        if let Some(caps) = DAMAGE_RE.captures(content) {
            let target = js_trim(&caps[1]).to_string();
            let amount = parse_french_number(&caps[3])?;
            let tail = caps.get(4).map_or("", |m| m.as_str());
            let fight_id = self.resolve_fight_id_for_name(&target);
            let time_ms = time_to_ms(&time);
            let state = self.state_mut(fight_id);
            state.last_action_ms = Some(time_ms);
            if &caps[2] == "-" {
                if let Some(self_tag) = self_inflicted_damage_tag(tail) {
                    let (_, _, element) =
                        state.resolve_effect_tail(&target, tail, true, false, false);
                    return Some(LogEntry::Heal {
                        time,
                        attacker: target.clone(),
                        target,
                        spell: self_tag,
                        element,
                        amount: -amount,
                        fight_id,
                    });
                }
                let (attacker, spell, element) =
                    state.resolve_effect_tail(&target, tail, false, true, true);
                state.last_damage = Some((attacker.clone(), target.clone()));
                return Some(LogEntry::Damage {
                    time,
                    target,
                    attacker,
                    spell,
                    element,
                    amount,
                    fight_id,
                });
            }
            let (attacker, spell, element) =
                state.resolve_effect_tail(&target, tail, true, false, false);
            return Some(LogEntry::Heal {
                time,
                target,
                attacker,
                spell,
                element,
                amount,
                fight_id,
            });
        }
        if let Some(caps) = ARMOR_RE.captures(content) {
            if &caps[2] == "-" {
                // Perte d'armure : hors périmètre, seule l'armure DONNÉE compte.
                return None;
            }
            let target = js_trim(&caps[1]).to_string();
            let amount = parse_french_number(&caps[3])?;
            let tail = caps.get(4).map_or("", |m| m.as_str());
            let fight_id = self.resolve_fight_id_for_name(&target);
            let time_ms = time_to_ms(&time);
            let state = self.state_mut(fight_id);
            state.last_action_ms = Some(time_ms);
            let (attacker, spell, _) = state.resolve_effect_tail(&target, tail, true, false, false);
            return Some(LogEntry::Armor {
                time,
                target,
                attacker,
                spell,
                amount,
                fight_id,
            });
        }
        None
    }

    /// Le client écrit souvent deux fois le même événement à quelques millisecondes d'écart.
    /// Signature : l'entrée sans son heure (échange : côtés triés ; fin de combat : sans résultat).
    fn is_duplicate(&mut self, entry: &LogEntry) -> bool {
        if matches!(
            entry,
            LogEntry::Loot { .. } | LogEntry::FighterJoined { .. }
        ) {
            return false;
        }
        let now_ms = time_to_ms(entry.time());
        let mut normalized = entry.clone();
        normalized.time_mut().clear();
        match &mut normalized {
            LogEntry::TradeCompleted { sides, .. } => {
                sides.sort_by(|a, b| a.player_name.cmp(&b.player_name));
            }
            LogEntry::CombatEnd { result, .. } => *result = FightResult::Won,
            _ => {}
        }
        let signature = format!("{normalized:?}");
        let previous = self.recent_signatures.insert(signature, now_ms);
        if self.recent_signatures.len() > MAX_SIGNATURES_BEFORE_PRUNE {
            self.recent_signatures
                .retain(|_, seen_at| now_ms - *seen_at <= DEDUPE_WINDOW_MS);
        }
        let window_ms = if matches!(entry, LogEntry::SpellCast { .. }) {
            SPELL_CAST_DEDUPE_WINDOW_MS
        } else {
            DEDUPE_WINDOW_MS
        };
        previous.is_some_and(|prev| (now_ms - prev).abs() <= window_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parser() -> LogParser {
        LogParser::new(Box::new(|_| false))
    }

    fn parse_all(parser: &mut LogParser, lines: &[&str]) -> Vec<LogEntry> {
        let mut out: Vec<LogEntry> = lines.iter().filter_map(|l| parser.parse_line(l)).collect();
        out.extend(parser.flush());
        out
    }

    fn header(time: &str, content: &str) -> String {
        format!("INFO {time} [AWT-EventQueue-0] (aEt:1) - {content}")
    }

    #[test]
    fn js_trim_suit_la_classe_d_espaces_de_javascript() {
        assert_eq!(js_trim("\u{FEFF} a \u{A0}"), "a");
        assert_eq!(js_trim("\u{85}a"), "\u{85}a");
    }

    #[test]
    fn heure_en_millisecondes() {
        assert_eq!(time_to_ms("01:02:03,004"), 3_723_004);
        assert_eq!(time_to_ms("1:02:03,004"), 0);
    }

    #[test]
    fn nombre_a_la_francaise() {
        assert_eq!(parse_french_number("1\u{202F}234 567"), Some(1_234_567));
        assert_eq!(parse_french_number("  "), None);
    }

    #[test]
    fn echange_a_deux_cotes() {
        let mut p = parser();
        let line = header(
            "10:00:00,000",
            "[Trade] Échange terminé : le joueur Alice donne : 10 K ; 2 x Bois (refId=1) 3x Fer (refId=-2) le joueur Bob donne : 0 K ;",
        );
        let entries = parse_all(&mut p, &[&line]);
        let [LogEntry::TradeCompleted { sides, .. }] = entries.as_slice() else {
            panic!("{entries:?}");
        };
        assert_eq!(sides[0].player_name, "Alice");
        assert_eq!(sides[0].kamas, 10);
        assert_eq!(
            sides[0].items,
            vec![
                TradeItem {
                    name: "Bois".into(),
                    quantity: 2
                },
                TradeItem {
                    name: "Fer".into(),
                    quantity: 3
                },
            ]
        );
        assert_eq!(sides[1].player_name, "Bob");
        assert!(sides[1].items.is_empty());
    }

    #[test]
    fn pv_exige_une_frontiere_de_mot_ascii() {
        let mut p = parser();
        let ok = header(
            "10:00:00,000",
            "[Information (combat)] Bouftou: -12 PV (Feu)",
        );
        let collé = header("10:00:01,000", "[Information (combat)] Bouftou: -12 PVx");
        let entries = parse_all(&mut p, &[&ok, &collé]);
        assert_eq!(entries.len(), 1);
        assert!(matches!(
            &entries[0],
            LogEntry::Damage {
                element: DamageElement::Feu,
                amount: 12,
                ..
            }
        ));
    }

    #[test]
    fn doublon_rapproche_ignore() {
        let mut p = parser();
        let a = header(
            "10:00:00,000",
            "[Information (jeu)] Vous avez perdu 5 kamas.",
        );
        let b = header(
            "10:00:00,500",
            "[Information (jeu)] Vous avez perdu 5 kamas.",
        );
        let c = header(
            "10:00:02,000",
            "[Information (jeu)] Vous avez perdu 5 kamas.",
        );
        assert_eq!(parse_all(&mut p, &[&a, &b, &c]).len(), 2);
    }
}
