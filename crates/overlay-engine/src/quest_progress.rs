//! **Suivi des quêtes** (2026-11-30) — ce que chaque personnage a validé, quand les validations
//! s'effacent, et à qui attribuer une réussite que le jeu écrit sans nom.
//!
//! `wakfu.log` écrit `! Achievement unlocked ! : <id>` **une fois par personnage** qui réussit,
//! sans dire lequel. On compte donc les lignes d'une même rafale (même quête, à quelques
//! millisecondes d'écart) puis on les croise avec les personnages joués qui n'ont pas encore la
//! quête : autant de candidats que de lignes, ce sont eux ; sinon le joueur tranche
//! ([`Attribution::Ask`]).
//!
//! Les validations ne sont jamais effacées en place : une validation compte tant qu'elle est
//! postérieure au début de la période en cours ([`period_start`]), calculé à la volée depuis
//! l'heure du nouveau jour que le joueur règle (minuit en heure d'hiver, 1 h en heure d'été — le
//! jeu ne l'écrit pas).

use std::collections::BTreeMap;

use chrono::{Datelike, Duration, Local, LocalResult, NaiveDate, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};

/// Heure du nouveau jour par défaut : 1 h, l'heure d'été française.
pub const DEFAULT_DAY_START_HOUR: u8 = 1;

/// Quand les validations d'une quête s'effacent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestReset {
    /// Une quête unique : une validation est définitive.
    #[default]
    Never,
    /// Au nouveau jour, à l'heure réglée.
    Daily,
    /// Chaque lundi, à l'heure réglée.
    Weekly,
    /// Seulement par le bouton « Remettre à zéro ».
    Manual,
}

impl QuestReset {
    pub const ALL: [QuestReset; 4] = [Self::Never, Self::Daily, Self::Weekly, Self::Manual];

    pub fn label(self) -> &'static str {
        match self {
            Self::Never => "Jamais",
            Self::Daily => "Chaque jour",
            Self::Weekly => "Chaque semaine",
            Self::Manual => "À la main",
        }
    }
}

/// Une réussite que l'overlay n'a pas su attribuer : `count` personnages parmi `candidates`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingSuccess {
    /// Instant de la rafale (ms UTC).
    pub at: i64,
    pub count: u32,
    pub candidates: Vec<String>,
}

/// Une quête suivie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackedQuest {
    pub id: i64,
    #[serde(default)]
    pub reset: QuestReset,
    /// Personnage → instant (ms UTC) de sa dernière validation.
    #[serde(default)]
    pub validated: BTreeMap<String, i64>,
    /// Réussites en attente d'un choix du joueur.
    #[serde(default)]
    pub pending: Vec<PendingSuccess>,
}

impl TrackedQuest {
    pub fn new(id: i64, reset: QuestReset) -> Self {
        Self {
            id,
            reset,
            validated: BTreeMap::new(),
            pending: Vec::new(),
        }
    }

    /// Le personnage a-t-il validé la quête dans la période en cours ?
    pub fn is_validated(&self, character: &str, since: Option<i64>) -> bool {
        self.validated
            .get(character)
            .is_some_and(|&at| since.is_none_or(|start| at >= start))
    }

    /// Combien de `characters` ont validé la quête dans la période en cours.
    pub fn validated_count<'a>(
        &self,
        characters: impl IntoIterator<Item = &'a str>,
        since: Option<i64>,
    ) -> usize {
        characters
            .into_iter()
            .filter(|name| self.is_validated(name, since))
            .count()
    }

    /// Valide (ou dévalide) un personnage à la main.
    pub fn set_validated(&mut self, character: &str, validated: bool, now_ms: i64) {
        if validated {
            self.validated.insert(character.to_string(), now_ms);
        } else {
            self.validated.remove(character);
        }
    }

    /// Efface toutes les validations (bouton « Remettre à zéro »).
    pub fn clear(&mut self) {
        self.validated.clear();
        self.pending.clear();
    }

    /// Retire les validations d'avant la période en cours : elles ne comptent plus, inutile de
    /// les garder dans le fichier de configuration.
    pub fn prune(&mut self, since: Option<i64>) {
        if let Some(start) = since {
            self.validated.retain(|_, at| *at >= start);
            self.pending.retain(|pending| pending.at >= start);
        }
    }
}

/// L'ensemble du suivi des quêtes, tel qu'il est enregistré.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestTracking {
    /// Les quêtes suivies, dans l'ordre de la pagination de l'overlay.
    #[serde(default)]
    pub quests: Vec<TrackedQuest>,
    /// La quête affichée par l'overlay (index dans `quests`).
    #[serde(default)]
    pub current: usize,
    /// Heure (0-23) du nouveau jour, locale.
    #[serde(default = "default_day_start_hour")]
    pub day_start_hour: u8,
}

fn default_day_start_hour() -> u8 {
    DEFAULT_DAY_START_HOUR
}

impl Default for QuestTracking {
    fn default() -> Self {
        Self {
            quests: Vec::new(),
            current: 0,
            day_start_hour: DEFAULT_DAY_START_HOUR,
        }
    }
}

impl QuestTracking {
    pub fn find(&self, id: i64) -> Option<&TrackedQuest> {
        self.quests.iter().find(|quest| quest.id == id)
    }

    pub fn find_mut(&mut self, id: i64) -> Option<&mut TrackedQuest> {
        self.quests.iter_mut().find(|quest| quest.id == id)
    }

    pub fn is_tracked(&self, id: i64) -> bool {
        self.find(id).is_some()
    }

    /// Suit une quête de plus, en dernière position.
    pub fn track(&mut self, id: i64, reset: QuestReset) {
        if !self.is_tracked(id) {
            self.quests.push(TrackedQuest::new(id, reset));
        }
    }

    /// Ne suit plus une quête ; l'overlay reste sur une quête valide.
    pub fn untrack(&mut self, id: i64) {
        self.quests.retain(|quest| quest.id != id);
        self.current = self.current.min(self.quests.len().saturating_sub(1));
    }

    /// La quête affichée par l'overlay.
    pub fn current(&self) -> Option<&TrackedQuest> {
        self.quests
            .get(self.current.min(self.quests.len().saturating_sub(1)))
    }

    /// Avance (`+1`) ou recule (`-1`) dans la pagination, en boucle.
    pub fn step(&mut self, delta: isize) {
        let len = self.quests.len();
        if len == 0 {
            self.current = 0;
            return;
        }
        let current = self.current.min(len - 1) as isize;
        self.current = (current + delta).rem_euclid(len as isize) as usize;
    }

    /// Début de la période en cours d'une quête suivie.
    pub fn since(&self, quest: &TrackedQuest, now_ms: i64) -> Option<i64> {
        period_start(quest.reset, now_ms, self.day_start_hour)
    }

    /// Retire de chaque quête ce qui n'appartient plus à sa période.
    pub fn prune(&mut self, now_ms: i64) {
        let hour = self.day_start_hour;
        for quest in &mut self.quests {
            quest.prune(period_start(quest.reset, now_ms, hour));
        }
    }
}

/// Début (ms UTC) de la période en cours : le dernier nouveau jour (ou le dernier lundi) à
/// `hour` heure locale. `None` quand les validations ne s'effacent pas d'elles-mêmes.
pub fn period_start(reset: QuestReset, now_ms: i64, hour: u8) -> Option<i64> {
    let weekly = match reset {
        QuestReset::Never | QuestReset::Manual => return None,
        QuestReset::Daily => false,
        QuestReset::Weekly => true,
    };
    let now = Local.timestamp_millis_opt(now_ms).single()?;
    let hour = u32::from(hour.min(23));
    let mut day = now.date_naive();
    if now.time() < NaiveTime::from_hms_opt(hour, 0, 0)? {
        day -= Duration::days(1);
    }
    if weekly {
        day -= Duration::days(i64::from(day.weekday().num_days_from_monday()));
    }
    local_ms(day, hour)
}

fn local_ms(day: NaiveDate, hour: u32) -> Option<i64> {
    let naive = day.and_hms_opt(hour, 0, 0)?;
    match Local.from_local_datetime(&naive) {
        LocalResult::Single(at) | LocalResult::Ambiguous(at, _) => Some(at.timestamp_millis()),
        // Heure sautée au passage à l'heure d'été : l'heure suivante.
        LocalResult::None => Local
            .from_local_datetime(&(naive + Duration::hours(1)))
            .earliest()
            .map(|at| at.timestamp_millis()),
    }
}

/// À qui attribuer une rafale de `count` réussites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attribution {
    /// Ces personnages, sans demander.
    Validate(Vec<String>),
    /// `count` personnages parmi `candidates`, au choix du joueur.
    Ask { count: u32, candidates: Vec<String> },
}

/// Croise une rafale avec les personnages joués.
///
/// - `played` : les personnages du compte en cours vus en jeu (titulaire et héros) ;
/// - `account` : tous les personnages du compte en cours, pour le choix quand les joués ne
///   suffisent pas ;
/// - `has_quest` : le personnage a-t-il déjà la quête dans la période en cours.
pub fn attribute(
    count: u32,
    played: &[String],
    account: &[String],
    has_quest: impl Fn(&str) -> bool,
) -> Attribution {
    let candidates: Vec<String> = played
        .iter()
        .filter(|name| !has_quest(name))
        .cloned()
        .collect();
    if count > 0 && candidates.len() == count as usize {
        return Attribution::Validate(candidates);
    }
    if candidates.len() > count as usize {
        return Attribution::Ask { count, candidates };
    }
    // Trop peu de joués connus : on propose tout le compte, les joués en tête.
    let mut wider = candidates;
    for name in account {
        if !has_quest(name) && !wider.contains(name) {
            wider.push(name.clone());
        }
    }
    if wider.len() == count as usize {
        return Attribution::Validate(wider);
    }
    Attribution::Ask {
        count,
        candidates: wider,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    fn at(day: u32, hour: u32, minute: u32) -> i64 {
        Local
            .from_local_datetime(
                &NaiveDate::from_ymd_opt(2026, 11, day)
                    .unwrap()
                    .and_hms_opt(hour, minute, 0)
                    .unwrap(),
            )
            .single()
            .unwrap()
            .timestamp_millis()
    }

    #[test]
    fn le_nouveau_jour_tombe_a_l_heure_reglee() {
        // Lundi 30 novembre 2026.
        assert_eq!(
            period_start(QuestReset::Daily, at(30, 0, 30), 1),
            Some(at(29, 1, 0))
        );
        assert_eq!(
            period_start(QuestReset::Daily, at(30, 1, 0), 1),
            Some(at(30, 1, 0))
        );
        assert_eq!(
            period_start(QuestReset::Daily, at(30, 0, 30), 0),
            Some(at(30, 0, 0))
        );
        assert_eq!(period_start(QuestReset::Never, at(30, 12, 0), 1), None);
        assert_eq!(period_start(QuestReset::Manual, at(30, 12, 0), 1), None);
    }

    #[test]
    fn la_semaine_commence_le_lundi() {
        // Jeudi 26 novembre → lundi 23 ; lundi 30 avant 1 h → lundi 23.
        assert_eq!(
            period_start(QuestReset::Weekly, at(26, 15, 0), 1),
            Some(at(23, 1, 0))
        );
        assert_eq!(
            period_start(QuestReset::Weekly, at(30, 0, 30), 1),
            Some(at(23, 1, 0))
        );
        assert_eq!(
            period_start(QuestReset::Weekly, at(30, 2, 0), 1),
            Some(at(30, 1, 0))
        );
    }

    #[test]
    fn une_validation_d_hier_ne_compte_plus() {
        let mut tracking = QuestTracking::default();
        tracking.track(3874, QuestReset::Daily);
        let quest = tracking.find_mut(3874).unwrap();
        quest.set_validated("Oumbra", true, at(29, 22, 0));
        quest.set_validated("Caliburnus", true, at(30, 9, 0));
        let quest = tracking.find(3874).unwrap();
        let since = tracking.since(quest, at(30, 12, 0));
        assert!(!quest.is_validated("Oumbra", since));
        assert!(quest.is_validated("Caliburnus", since));
        assert_eq!(
            quest.validated_count(["Oumbra", "Caliburnus", "Lux"], since),
            1
        );
        tracking.prune(at(30, 12, 0));
        assert_eq!(tracking.find(3874).unwrap().validated.len(), 1);
    }

    #[test]
    fn autant_de_candidats_que_de_lignes_valide_d_office() {
        let played = names(&["Machina", "Draco", "Zoroark"]);
        let account = names(&["Machina", "Draco", "Zoroark", "Lux"]);
        assert_eq!(
            attribute(3, &played, &account, |_| false),
            Attribution::Validate(played.clone())
        );
        // Zoroark l'avait déjà : 2 lignes, 2 candidats.
        assert_eq!(
            attribute(2, &played, &account, |name| name == "Zoroark"),
            Attribution::Validate(names(&["Machina", "Draco"]))
        );
    }

    #[test]
    fn trop_de_candidats_demande_au_joueur() {
        let played = names(&["Machina", "Draco", "Zoroark"]);
        assert_eq!(
            attribute(2, &played, &played, |_| false),
            Attribution::Ask {
                count: 2,
                candidates: played.clone()
            }
        );
    }

    #[test]
    fn sans_joues_connus_on_propose_le_compte() {
        let account = names(&["Oumbra", "Lux"]);
        assert_eq!(
            attribute(1, &[], &account, |name| name == "Lux"),
            Attribution::Validate(names(&["Oumbra"]))
        );
        assert_eq!(
            attribute(1, &[], &account, |_| false),
            Attribution::Ask {
                count: 1,
                candidates: account.clone()
            }
        );
    }

    #[test]
    fn la_pagination_boucle_et_reste_valide() {
        let mut tracking = QuestTracking::default();
        tracking.track(1, QuestReset::Never);
        tracking.track(2, QuestReset::Never);
        tracking.track(2, QuestReset::Never);
        assert_eq!(tracking.quests.len(), 2);
        tracking.step(-1);
        assert_eq!(tracking.current().unwrap().id, 2);
        tracking.step(1);
        assert_eq!(tracking.current().unwrap().id, 1);
        tracking.current = 1;
        tracking.untrack(2);
        assert_eq!(tracking.current, 0);
    }
}
