//! **Suppression d'une entrée de l'historique** (2026-11-28) — mode caché de la fenêtre
//! d'historique (Alt maintenu cinq secondes), pour retirer un doublon ou une ligne fautive.
//!
//! Supprimer la ligne ne suffit pas : la relecture du log (même signature) ou un nouvel import de
//! l'historique en ligne (même `client_key`) la recréerait. La suppression laisse donc une
//! **pierre tombale** par clé connue de la ligne (`deleted_entries`, migration 6), que l'écriture
//! depuis le log ([`crate::write`]) et l'import ([`crate::import`]) consultent avant d'insérer.

use rusqlite::{params, Connection, OptionalExtension};

use crate::{HistoryError, HistoryStore};

/// Le genre d'entrée supprimée : la table qui la porte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Fight,
    Purchase,
    Trade,
    Pact,
}

impl EntryKind {
    pub(crate) fn table(self) -> &'static str {
        match self {
            Self::Fight => "fights",
            Self::Purchase => "purchases",
            Self::Trade => "trades",
            Self::Pact => "pact_extractions",
        }
    }
}

/// Une pierre tombale existe-t-elle pour cette clé (signature ou `client_key`) de `table` ?
pub(crate) fn is_deleted(conn: &Connection, table: &str, key: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT 1 FROM deleted_entries WHERE table_name = ?1 AND key = ?2",
        params![table, key],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
}

impl HistoryStore {
    /// Supprime l'entrée `id` de `kind` (combat : participants et butin avec, par cascade) et note
    /// ses clés pour qu'elle ne revienne ni du log ni de l'import. Rend `false` si elle n'existait
    /// plus.
    pub fn delete_entry(
        &self,
        kind: EntryKind,
        id: i64,
        now_ms: i64,
    ) -> Result<bool, HistoryError> {
        let table = kind.table();
        let tx = self.conn.unchecked_transaction()?;
        let keys: Option<(String, Option<String>)> = tx
            .query_row(
                &format!("SELECT signature, client_key FROM {table} WHERE id = ?1"),
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((signature, client_key)) = keys else {
            return Ok(false);
        };
        for key in std::iter::once(signature).chain(client_key) {
            tx.execute(
                "INSERT OR IGNORE INTO deleted_entries (table_name, key, deleted_at)
                 VALUES (?1, ?2, ?3)",
                params![table, key, now_ms],
            )?;
        }
        tx.execute(&format!("DELETE FROM {table} WHERE id = ?1"), [id])?;
        tx.commit()?;
        Ok(true)
    }
}
