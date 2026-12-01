//! **Le suivi des quêtes côté hôte** (2026-11-30) — l'état partagé par les deux binaires (Windows
//! et X11) : ce qui est suivi et validé (`data/quest-progress.json`), l'attribution des réussites
//! que le moteur remonte (`overlay_engine::QuestBurst`), et les gestes du panneau en jeu
//! (`panels::quest_overlay`).
//!
//! L'avancement vit dans son propre fichier, comme les compteurs du Suivi
//! (`watchlist-counts.json`) : il change à chaque réussite, `config.toml` n'a pas à être réécrit
//! pour autant. Les réglages d'affichage (position, verrou, mode compact) restent dans la config.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc;

use overlay_engine::quest_progress::{attribute, Attribution};
use overlay_engine::{
    quest_event, Gender, PendingSuccess, QuestBurst, QuestIndex, QuestTracking, Roster, SyncEvent,
};

use crate::panels::quest_overlay::{QuestAction, QuestCharacter, QuestMenuEntry, QuestView};

const FILE_NAME: &str = "quest-progress.json";

/// L'état du suivi des quêtes tenu par l'hôte.
#[derive(Debug, Default)]
pub struct QuestHost {
    pub tracking: QuestTracking,
    path: Option<PathBuf>,
    /// Choix remis à plus tard pendant cette session : `(quête, instant de la rafale)`.
    deferred: HashSet<(i64, i64)>,
}

impl QuestHost {
    /// Lit `data/quest-progress.json` ; un fichier absent ou illisible donne un suivi vide.
    pub fn load() -> Self {
        let path = overlay_engine::app_dirs::project_dirs("wakfu-companion-overlay")
            .map(|dirs| dirs.data_dir().join(FILE_NAME));
        let tracking = path
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| {
                serde_json::from_str::<QuestTracking>(&text)
                    .map_err(|err| tracing::warn!(%err, "[quêtes] avancement illisible, ignoré"))
                    .ok()
            })
            .unwrap_or_default();
        let mut host = Self {
            tracking,
            path,
            deferred: HashSet::new(),
        };
        host.tracking.prune(overlay_engine::log_time::now_ms());
        host
    }

    /// Un suivi en mémoire seulement (tests, essai automatique).
    pub fn in_memory(tracking: QuestTracking) -> Self {
        Self {
            tracking,
            path: None,
            deferred: HashSet::new(),
        }
    }

    /// Écrit l'avancement (écriture atomique : fichier temporaire puis renommage).
    pub fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        let text = match serde_json::to_string_pretty(&self.tracking) {
            Ok(text) => text,
            Err(err) => {
                tracing::warn!(%err, "[quêtes] avancement non sérialisable");
                return;
            }
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let temporary = path.with_extension("json.tmp");
        if let Err(err) =
            std::fs::write(&temporary, text).and_then(|()| std::fs::rename(&temporary, path))
        {
            tracing::warn!(%err, "[quêtes] avancement non écrit");
        }
    }

    /// Remplace la liste suivie et l'heure du nouveau jour par celles validées dans les Options,
    /// en gardant les validations des quêtes restées suivies.
    pub fn apply_options(&mut self, draft: &QuestTracking) {
        let mut quests = Vec::with_capacity(draft.quests.len());
        for wanted in &draft.quests {
            let mut quest = self
                .tracking
                .find(wanted.id)
                .cloned()
                .unwrap_or_else(|| wanted.clone());
            quest.reset = wanted.reset;
            // « Remettre à zéro » dans les Options vide le brouillon : on le suit.
            if wanted.validated.is_empty() {
                quest.validated.clear();
                quest.pending.clear();
            }
            quests.push(quest);
        }
        let current_id = self.tracking.current().map(|q| q.id);
        self.tracking.quests = quests;
        self.tracking.day_start_hour = draft.day_start_hour;
        self.tracking.current = current_id
            .and_then(|id| self.tracking.quests.iter().position(|q| q.id == id))
            .unwrap_or(0);
        self.save();
    }

    /// Applique une rafale de réussites remontée par le moteur. Rend les événements d'historique
    /// à renvoyer (les noms attribués).
    pub fn apply_burst(
        &mut self,
        burst: &QuestBurst,
        roster: Option<&Roster>,
        window_characters: &[String],
    ) -> Vec<SyncEvent> {
        let now = overlay_engine::log_time::now_ms();
        let hour = self.tracking.day_start_hour;
        let Some(quest) = self.tracking.find_mut(burst.quest_id) else {
            return Vec::new();
        };
        let since = overlay_engine::quest_period_start(quest.reset, now, hour);
        if since.is_some_and(|start| burst.at_ms < start) {
            return Vec::new();
        }
        // Déjà vue (relecture du fichier) : les validations sont au moins aussi récentes.
        if quest.pending.iter().any(|p| p.at == burst.at_ms) {
            return Vec::new();
        }
        // Candidats : l'équipe du combat qui a déclenché la rafale — deux instances du jeu ont
        // chacune leur combat. Hors combat (PNJ) : les seuls personnages connectés.
        let source: &[String] = if burst.fight.is_some() {
            &burst.played
        } else {
            window_characters
        };
        let mut played: Vec<String> = Vec::new();
        for name in source {
            let canonical = canonical_name(roster, name).unwrap_or_else(|| name.clone());
            if !played.contains(&canonical) {
                played.push(canonical);
            }
        }
        let already = |name: &str| {
            quest
                .validated
                .get(name)
                .is_some_and(|&at| since.is_none_or(|start| at >= start))
        };
        // Une rafale déjà comptée : chacun de ses personnages a une validation à son instant.
        if quest
            .validated
            .values()
            .filter(|&&at| at == burst.at_ms)
            .count()
            >= burst.count as usize
        {
            return Vec::new();
        }
        let decision = attribute(burst.count, &played, already);
        match decision {
            Attribution::Validate(names) => {
                for name in &names {
                    quest.validated.insert(name.clone(), burst.at_ms);
                }
                tracing::info!(
                    quest = burst.quest_id,
                    count = burst.count,
                    fight = ?burst.fight,
                    personnages = ?names,
                    "[quêtes] réussite attribuée d'office"
                );
                let events = names
                    .into_iter()
                    .enumerate()
                    .map(|(ordinal, name)| {
                        quest_event(burst.quest_id, burst.at_ms, ordinal as u32, Some(name))
                    })
                    .collect();
                self.save();
                events
            }
            Attribution::Ask { count, candidates } => {
                if burst.initial || candidates.is_empty() {
                    return Vec::new();
                }
                tracing::info!(
                    quest = burst.quest_id,
                    count,
                    fight = ?burst.fight,
                    candidates = ?candidates,
                    "[quêtes] réussite à attribuer par le joueur"
                );
                quest.pending.push(PendingSuccess {
                    at: burst.at_ms,
                    count,
                    candidates,
                });
                // La quête qui attend un choix passe à l'écran.
                if let Some(index) = self
                    .tracking
                    .quests
                    .iter()
                    .position(|q| q.id == burst.quest_id)
                {
                    self.tracking.current = index;
                }
                self.save();
                Vec::new()
            }
        }
    }

    /// Applique un geste du panneau en jeu. Rend les événements d'historique à renvoyer.
    pub fn apply_action(&mut self, action: &QuestAction) -> Vec<SyncEvent> {
        let now = overlay_engine::log_time::now_ms();
        let mut events = Vec::new();
        match action {
            QuestAction::Step(delta) => self.tracking.step(*delta),
            QuestAction::Select(index) => {
                if *index < self.tracking.quests.len() {
                    self.tracking.current = *index;
                }
            }
            // Le mode compact est un réglage d'affichage, tenu par l'hôte dans sa config.
            QuestAction::SetCompact(_) => return events,
            QuestAction::Validate(name) => {
                let current = self.current_index();
                if let Some(quest) = current.and_then(|i| self.tracking.quests.get_mut(i)) {
                    quest.set_validated(name, true, now);
                    tracing::info!(quest = quest.id, "[quêtes] personnage validé à la main");
                }
            }
            QuestAction::ResolvePending(names) => {
                let current = self.current_index();
                if let Some(quest) = current.and_then(|i| self.tracking.quests.get_mut(i)) {
                    if !quest.pending.is_empty() {
                        let pending = quest.pending.remove(0);
                        for (ordinal, name) in names.iter().enumerate() {
                            quest.validated.insert(name.clone(), pending.at);
                            events.push(quest_event(
                                quest.id,
                                pending.at,
                                ordinal as u32,
                                Some(name.clone()),
                            ));
                        }
                        self.deferred.remove(&(quest.id, pending.at));
                    }
                }
            }
            QuestAction::DeferPending => {
                if let Some(quest) = self.tracking.current() {
                    if let Some(pending) = quest.pending.first() {
                        self.deferred.insert((quest.id, pending.at));
                    }
                }
                return events;
            }
            QuestAction::ReopenPending => {
                if let Some(quest) = self.tracking.current() {
                    if let Some(pending) = quest.pending.first() {
                        self.deferred.remove(&(quest.id, pending.at));
                    }
                }
                return events;
            }
        }
        self.save();
        events
    }

    fn current_index(&self) -> Option<usize> {
        (!self.tracking.quests.is_empty())
            .then(|| self.tracking.current.min(self.tracking.quests.len() - 1))
    }

    /// Ce que le panneau en jeu affiche pour la fenêtre du personnage `active_character`, `None`
    /// quand aucune quête n'est suivie.
    pub fn view<'a>(
        &'a self,
        index: &'a QuestIndex,
        roster: Option<&Roster>,
        active_character: &str,
    ) -> Option<QuestView<'a>> {
        let current = self.current_index()?;
        let now = overlay_engine::log_time::now_ms();
        let account = account_characters(roster, active_character);
        let quests = self
            .tracking
            .quests
            .iter()
            .map(|quest| {
                let since = self.tracking.since(quest, now);
                QuestMenuEntry {
                    id: quest.id,
                    entry: index.get(quest.id),
                    done: quest.validated_count(account.iter().map(|c| c.0.as_str()), since),
                    total: account.len(),
                }
            })
            .collect();
        let quest = &self.tracking.quests[current];
        let since = self.tracking.since(quest, now);
        let characters = account
            .into_iter()
            .map(|(name, class_name, gender)| QuestCharacter {
                validated: quest.is_validated(&name, since),
                name,
                class_name,
                gender,
            })
            .collect();
        let pending = quest.pending.first();
        if let Some(pending) = pending {
            crate::panels::quest_overlay::set_candidate_classes(
                pending.candidates.iter().filter_map(|name| {
                    let character = find_character(roster, name)?;
                    Some((name.clone(), character.0, character.1))
                }),
            );
        }
        Some(QuestView {
            quests,
            current,
            characters,
            pending,
            pending_deferred: pending.is_some_and(|p| self.deferred.contains(&(quest.id, p.at))),
        })
    }

    /// Avancement d'une quête sur tous les personnages déclarés (onglet Suivi des Options).
    pub fn progress(&self, id: i64, roster: Option<&Roster>) -> (usize, usize) {
        let all = all_characters(roster);
        let now = overlay_engine::log_time::now_ms();
        match self.tracking.find(id) {
            Some(quest) => {
                let since = self.tracking.since(quest, now);
                (
                    quest.validated_count(all.iter().map(|c| c.0.as_str()), since),
                    all.len(),
                )
            }
            None => (0, all.len()),
        }
    }
}

/// **Ce que les deux hôtes tiennent du suivi des quêtes** — l'avancement, les canaux du moteur et
/// de l'historique, et les réglages d'affichage du panneau en jeu (lus et écrits dans
/// `config.toml` par l'hôte). Regroupé ici pour que `main.rs` et le binaire X11 n'en dupliquent
/// que le câblage des fenêtres.
#[derive(Debug, Default)]
pub struct QuestRuntime {
    pub host: QuestHost,
    /// Les rafales que le moteur remonte (`engine_thread::EngineHandles::quests`).
    pub bursts: Option<mpsc::Receiver<QuestBurst>>,
    /// Vers le thread Historique : les réussites attribuées après coup y repartent nommées.
    pub history: Option<mpsc::Sender<Vec<SyncEvent>>>,
    pub position: Option<(i32, i32)>,
    pub locked: bool,
    pub compact: bool,
}

impl QuestRuntime {
    /// Les réglages d'affichage de la config, l'avancement lu sur le disque.
    pub fn new(position: Option<(i32, i32)>, locked: bool, compact: bool) -> Self {
        Self {
            host: QuestHost::load(),
            bursts: None,
            history: None,
            position,
            locked,
            compact,
        }
    }

    /// Le panneau en jeu a-t-il quelque chose à montrer ?
    pub fn has_quests(&self) -> bool {
        !self.host.tracking.quests.is_empty()
    }

    /// Attribue les rafales arrivées depuis le dernier tick. `true` si l'avancement a changé.
    pub fn poll(&mut self, roster: Option<&Roster>, window_characters: &[String]) -> bool {
        let Some(bursts) = &self.bursts else {
            return false;
        };
        let received: Vec<QuestBurst> = bursts.try_iter().collect();
        if received.is_empty() {
            return false;
        }
        let mut events = Vec::new();
        for burst in &received {
            events.extend(self.host.apply_burst(burst, roster, window_characters));
        }
        self.send(events);
        true
    }

    /// Applique les gestes du panneau en jeu. `true` si un réglage d'affichage a changé (la
    /// config est alors à réécrire).
    pub fn apply_actions(&mut self, actions: &[QuestAction]) -> bool {
        let mut display_changed = false;
        let mut events = Vec::new();
        for action in actions {
            if let QuestAction::SetCompact(compact) = action {
                if self.compact != *compact {
                    self.compact = *compact;
                    display_changed = true;
                }
                continue;
            }
            events.extend(self.host.apply_action(action));
        }
        self.send(events);
        display_changed
    }

    fn send(&self, events: Vec<SyncEvent>) {
        if events.is_empty() {
            return;
        }
        if let Some(history) = &self.history {
            let _ = history.send(events);
        }
    }

    /// Les icônes embarquées, posées dans le magasin d'icônes avant tout rendu.
    pub fn preload_icons(store: &crate::remote_icons::RemoteIconStore) {
        for &id in overlay_engine::quests::EMBEDDED_ICONS {
            if let (Some(bytes), Some(icon)) = (
                overlay_engine::quests::embedded_icon(id),
                overlay_engine::QuestIcon::Embedded(id).icon_ref(),
            ) {
                store.preload(&icon, bytes);
            }
        }
    }
}

/// Le nom du roster pour un nom lu en jeu (casse, accents).
fn canonical_name(roster: Option<&Roster>, name: &str) -> Option<String> {
    find_character(roster, name).map(|_| {
        let key = overlay_engine::roster::normalize_wakfu_name(name);
        roster
            .into_iter()
            .flat_map(|r| r.accounts.iter())
            .flat_map(|a| a.characters.iter())
            .find(|c| overlay_engine::roster::normalize_wakfu_name(&c.name) == key)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| name.to_string())
    })
}

fn find_character(roster: Option<&Roster>, name: &str) -> Option<(String, Gender)> {
    let key = overlay_engine::roster::normalize_wakfu_name(name);
    roster?
        .accounts
        .iter()
        .flat_map(|a| a.characters.iter())
        .find(|c| overlay_engine::roster::normalize_wakfu_name(&c.name) == key)
        .map(|c| (c.class_name.clone(), c.gender))
}

/// Les personnages du compte qui contient `name`, dans l'ordre déclaré.
fn account_characters(roster: Option<&Roster>, name: &str) -> Vec<(String, String, Gender)> {
    let Some(roster) = roster else {
        return Vec::new();
    };
    let key = overlay_engine::roster::normalize_wakfu_name(name);
    roster
        .accounts
        .iter()
        .find(|account| {
            account
                .characters
                .iter()
                .any(|c| overlay_engine::roster::normalize_wakfu_name(&c.name) == key)
        })
        .map(|account| {
            account
                .characters
                .iter()
                .map(|c| (c.name.clone(), c.class_name.clone(), c.gender))
                .collect()
        })
        .unwrap_or_default()
}

/// Tous les personnages déclarés, tous comptes confondus.
pub fn all_characters(roster: Option<&Roster>) -> Vec<(String, String, Gender)> {
    roster
        .into_iter()
        .flat_map(|r| r.accounts.iter())
        .flat_map(|a| a.characters.iter())
        .map(|c| (c.name.clone(), c.class_name.clone(), c.gender))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use overlay_engine::{QuestReset, RosterAccount, RosterCharacter};

    fn roster() -> Roster {
        let character = |name: &str| RosterCharacter {
            name: name.to_string(),
            class_name: "Cra".to_string(),
            gender: Gender::F,
        };
        let mut account = RosterAccount::new("", None);
        account.characters = vec![
            character("Machina"),
            character("Draco"),
            character("Zoroark"),
        ];
        let mut other = RosterAccount::new("Second", None);
        other.characters = vec![character("Lux")];
        Roster {
            accounts: vec![account, other],
        }
    }

    fn burst(count: u32, played: &[&str], initial: bool) -> QuestBurst {
        QuestBurst {
            quest_id: 3874,
            at_ms: overlay_engine::log_time::now_ms(),
            count,
            fight: Some(1),
            played: played.iter().map(|s| s.to_string()).collect(),
            initial,
        }
    }

    fn host() -> QuestHost {
        let mut tracking = QuestTracking::default();
        tracking.track(3874, QuestReset::Daily);
        QuestHost::in_memory(tracking)
    }

    #[test]
    fn une_rafale_qui_tombe_juste_valide_et_nomme_l_historique() {
        let mut host = host();
        let roster = roster();
        let events = host.apply_burst(&burst(2, &["machina", "Draco"], false), Some(&roster), &[]);
        assert_eq!(events.len(), 2);
        let view = host
            .view(QuestIndex::embedded(), Some(&roster), "Draco")
            .unwrap();
        assert_eq!(view.quests[0].done, 2);
        assert_eq!(view.quests[0].total, 3);
        // Relue au redémarrage : rien de plus.
        let again = host.tracking.quests[0]
            .validated
            .values()
            .next()
            .copied()
            .unwrap();
        let replay = QuestBurst {
            at_ms: again,
            ..burst(2, &["Machina", "Draco"], true)
        };
        assert!(host.apply_burst(&replay, Some(&roster), &[]).is_empty());
    }

    #[test]
    fn une_rafale_ambigue_demande_puis_se_resout() {
        let mut host = host();
        let roster = roster();
        host.apply_burst(&burst(1, &["Machina", "Draco"], false), Some(&roster), &[]);
        assert_eq!(host.tracking.quests[0].pending.len(), 1);
        let events = host.apply_action(&QuestAction::ResolvePending(vec!["Draco".to_string()]));
        assert_eq!(events.len(), 1);
        assert!(host.tracking.quests[0].pending.is_empty());
        assert!(host.tracking.quests[0].validated.contains_key("Draco"));
    }

    #[test]
    fn le_rattrapage_ne_demande_jamais() {
        let mut host = host();
        let roster = roster();
        host.apply_burst(&burst(1, &["Machina", "Draco"], true), Some(&roster), &[]);
        assert!(host.tracking.quests[0].pending.is_empty());
    }

    #[test]
    fn une_quete_non_suivie_est_ignoree() {
        let mut host = QuestHost::in_memory(QuestTracking::default());
        assert!(host
            .apply_burst(&burst(1, &["Machina"], false), Some(&roster()), &[])
            .is_empty());
    }
}
