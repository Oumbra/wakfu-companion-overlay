//! **Réussites de quêtes et d'exploits** (2026-11-30) — la table `quest_completions`, lue pour la
//! section « Quêtes » et « Exploits débloqués » du Récap.

use std::collections::BTreeMap;

use rusqlite::params;

use crate::{HistoryError, HistoryStore};

/// Une quête réussie pendant une période.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestTally {
    pub quest_id: i64,
    /// Nombre de réussites (une par personnage et par fois).
    pub count: u32,
    /// Les personnages connus, du plus fréquent au moins fréquent (puis par nom).
    pub characters: Vec<(String, u32)>,
    /// Réussites dont l'overlay ne connaît pas le personnage.
    pub unattributed: u32,
    /// Dernière réussite de la période (ms UTC).
    pub last_at: i64,
}

impl HistoryStore {
    /// Les réussites de la période `[since_ms, until_ms)`, une entrée par quête, de la plus
    /// souvent réussie à la moins souvent (puis par id).
    pub fn period_quests(
        &self,
        since_ms: i64,
        until_ms: i64,
    ) -> Result<Vec<QuestTally>, HistoryError> {
        let mut statement = self.connection().prepare_cached(
            "SELECT quest_id, character, COUNT(*), MAX(occurred_at)
             FROM quest_completions
             WHERE occurred_at >= ?1 AND occurred_at < ?2
             GROUP BY quest_id, character",
        )?;
        let rows = statement.query_map(params![since_ms, until_ms], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        let mut tallies: BTreeMap<i64, QuestTally> = BTreeMap::new();
        for row in rows {
            let (quest_id, character, count, last_at) = row?;
            let count = u32::try_from(count).unwrap_or(u32::MAX);
            let tally = tallies.entry(quest_id).or_insert_with(|| QuestTally {
                quest_id,
                count: 0,
                characters: Vec::new(),
                unattributed: 0,
                last_at,
            });
            tally.count += count;
            tally.last_at = tally.last_at.max(last_at);
            match character {
                Some(name) => tally.characters.push((name, count)),
                None => tally.unattributed += count,
            }
        }
        let mut list: Vec<QuestTally> = tallies.into_values().collect();
        for tally in &mut list {
            tally
                .characters
                .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        }
        list.sort_by(|a, b| b.count.cmp(&a.count).then(a.quest_id.cmp(&b.quest_id)));
        Ok(list)
    }
}
