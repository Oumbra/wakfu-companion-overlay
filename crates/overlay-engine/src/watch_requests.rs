//! **Demandes de suivi venues de la fenêtre d'historique** (2026-11-28).
//!
//! Le clic droit sur un ennemi du détail d'un combat le suit (`addWatchedEnemy` du site). Mais la
//! fenêtre d'historique est un **processus à part** (`--historique`), sans moteur : la liste suivie
//! vit dans l'overlay. La fenêtre dépose donc la demande dans un petit fichier du dossier de
//! données ([`push`]) ; le thread moteur de l'overlay le relit ([`take`]), ajoute ce qui manque à
//! la liste ([`merge`]) et l'applique comme une validation de l'onglet « Suivi ». Un overlay
//! fermé trouve la demande à son prochain démarrage.
//!
//! [`take`] renomme le fichier avant de le lire : une demande déposée pendant la lecture tombe
//! dans un fichier neuf et attend le tour suivant au lieu d'être perdue. Une demande en double est
//! sans effet ([`merge`] suit la règle de doublon du site).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::watchlist::{WatchlistEntry, WatchlistKind, WatchlistMode};

/// Un élément à suivre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchRequest {
    pub kind: WatchlistKind,
    pub name: String,
    /// Id du référentiel (monstre ou objet), s'il est connu.
    #[serde(rename = "catalogId", default)]
    pub catalog_id: Option<i64>,
}

/// `<dossier de données de l'overlay>/suivi-demandes.json`.
pub fn default_path() -> PathBuf {
    crate::app_dirs::project_dirs("wakfu-companion-overlay")
        .map(|dirs| dirs.data_dir().join("suivi-demandes.json"))
        .unwrap_or_else(|| PathBuf::from("suivi-demandes.json"))
}

fn read(path: &Path) -> Vec<WatchRequest> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

/// Ajoute `request` aux demandes en attente (écriture dans un fichier temporaire, puis
/// renommage : l'overlay ne lit jamais un fichier à moitié écrit).
pub fn push(path: &Path, request: WatchRequest) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut pending = read(path);
    if !pending.contains(&request) {
        pending.push(request);
    }
    let temp = path.with_extension("json.ecriture");
    std::fs::write(&temp, serde_json::to_string(&pending)?)?;
    std::fs::rename(&temp, path)
}

/// Prend toutes les demandes en attente (le fichier disparaît). Vide si rien n'attend.
pub fn take(path: &Path) -> Vec<WatchRequest> {
    let taken = path.with_extension("json.prise");
    if std::fs::rename(path, &taken).is_err() {
        return Vec::new();
    }
    let requests = read(&taken);
    let _ = std::fs::remove_file(&taken);
    requests
}

/// La liste `current` complétée des demandes qui n'y sont pas encore, en mode incrémental (`up`,
/// comme `addWatched` du site) — `None` si rien ne change. Doublon : même genre, et même id quand
/// les deux en ont un, sinon même nom à la casse près.
pub fn merge(current: &[WatchlistEntry], requests: &[WatchRequest]) -> Option<Vec<WatchlistEntry>> {
    let mut entries = current.to_vec();
    for request in requests {
        let name = request.name.trim();
        if name.is_empty() {
            continue;
        }
        let duplicate = entries.iter().any(|entry| {
            entry.kind == request.kind
                && match (entry.catalog_id, request.catalog_id) {
                    (Some(a), Some(b)) => a == b,
                    _ => entry.name.to_lowercase() == name.to_lowercase(),
                }
        });
        if !duplicate {
            entries.push(WatchlistEntry {
                name: name.to_string(),
                kind: request.kind,
                mode: WatchlistMode::Up,
                count: 0,
                countdown_target: 0,
                catalog_id: request.catalog_id,
            });
        }
    }
    (entries.len() != current.len()).then_some(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enemy(name: &str, id: Option<i64>) -> WatchRequest {
        WatchRequest {
            kind: WatchlistKind::Enemy,
            name: name.to_string(),
            catalog_id: id,
        }
    }

    #[test]
    fn une_demande_deposee_se_reprend_une_seule_fois() {
        let dir = std::env::temp_dir().join(format!("suivi-demandes-{}", std::process::id()));
        let path = dir.join("suivi-demandes.json");
        push(&path, enemy("Royal Skouale", Some(5121))).unwrap();
        push(&path, enemy("Royal Skouale", Some(5121))).unwrap();
        push(&path, enemy("Bouftou", None)).unwrap();
        assert_eq!(
            take(&path),
            vec![enemy("Royal Skouale", Some(5121)), enemy("Bouftou", None)]
        );
        assert!(take(&path).is_empty(), "le fichier a été consommé");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn la_fusion_ignore_ce_qui_est_deja_suivi() {
        let current = merge(&[], &[enemy("Bouftou", None)]).unwrap();
        assert_eq!(current[0].mode, WatchlistMode::Up);
        assert_eq!(merge(&current, &[enemy("bouftou", None)]), None);
        let with_id = merge(&current, &[enemy("Royal Skouale", Some(1))]).unwrap();
        assert_eq!(with_id.len(), 2);
        assert_eq!(
            merge(&with_id, &[enemy("Autre nom", Some(1))]),
            None,
            "même id"
        );
        let item = WatchRequest {
            kind: WatchlistKind::Item,
            name: "Bouftou".to_string(),
            catalog_id: None,
        };
        assert_eq!(merge(&current, &[item]).unwrap().len(), 2, "autre genre");
    }
}
