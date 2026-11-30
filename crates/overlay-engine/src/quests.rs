//! **Référentiel des quêtes et exploits** (2026-11-30) — `assets/quests.json`, généré par
//! `tools/quetes/generer.py`, compilé dans le binaire comme le reste du référentiel.
//!
//! Une entrée par quête ou exploit du jeu : son identifiant est celui que `wakfu.log` écrit dans
//! `! Achievement unlocked ! : <id>` — c'est la seule ligne qui nomme une réussite sans ambiguïté
//! (le chat dit « Vous avez réussi la quête X », mais 50 noms sont partagés par plusieurs quêtes).
//!
//! Le fichier ne garde que le français, une entrée par ligne :
//! `[id, "nom", "type", iconId | null, "Catégorie › Sous-catégorie", drapeaux]`.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::catalog::{IconKind, IconRef};
use crate::roster::normalize_wakfu_name;

const QUESTS_JSON: &str = include_str!("../../../assets/quests.json");

/// Bit des drapeaux : l'icône n'est pas sur wakassets mais embarquée (`assets/quest-icons/`).
const FLAG_EMBEDDED_ICON: i64 = 1;
/// Bit des drapeaux : réussite cachée dans le jeu tant qu'elle n'est pas obtenue.
const FLAG_HIDDEN: i64 = 2;

/// Le genre d'une entrée, tel que le référentiel le nomme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum QuestKind {
    Main,
    Secondary,
    Repeatable,
    Event,
    Epic,
    /// Un exploit : obtenu une fois par personnage, jamais répété.
    Exploit,
}

impl QuestKind {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "main" => Self::Main,
            "secondary" => Self::Secondary,
            "repeatable" => Self::Repeatable,
            "event" => Self::Event,
            "epic" => Self::Epic,
            "exploit" => Self::Exploit,
            _ => return None,
        })
    }

    /// Libellé court, celui de la pastille de type.
    pub fn label(self) -> &'static str {
        match self {
            Self::Main => "Principale",
            Self::Secondary => "Secondaire",
            Self::Repeatable => "Répétable",
            Self::Event => "Événement",
            Self::Epic => "Épique",
            Self::Exploit => "Exploit",
        }
    }

    pub fn is_exploit(self) -> bool {
        self == Self::Exploit
    }
}

/// L'icône d'une quête : distante (wakassets `achievements/<n>.png`) ou embarquée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuestIcon {
    Remote(i64),
    Embedded(i64),
    None,
}

impl QuestIcon {
    /// La référence pour le magasin d'icônes partagé avec les objets. Une icône embarquée y a la
    /// même forme qu'une distante : l'interface l'y précharge au démarrage depuis
    /// [`embedded_icon`], si bien qu'elle n'est jamais demandée au réseau.
    pub fn icon_ref(self) -> Option<IconRef> {
        match self {
            Self::Remote(id) | Self::Embedded(id) => Some(IconRef {
                kind: IconKind::Achievement,
                gfx_id: id.to_string(),
            }),
            Self::None => None,
        }
    }
}

/// Une quête ou un exploit du référentiel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestEntry {
    pub id: i64,
    pub name: String,
    pub kind: QuestKind,
    pub icon: QuestIcon,
    /// Catégories, de la plus large à la plus fine, jointes par « › ». Peut être vide.
    pub path: String,
    pub hidden: bool,
    normalized: String,
}

/// L'index des quêtes, construit une fois depuis le fichier embarqué.
#[derive(Debug, Default)]
pub struct QuestIndex {
    entries: Vec<QuestEntry>,
    by_id: HashMap<i64, usize>,
}

impl QuestIndex {
    /// L'index partagé, construit au premier appel (~3 000 entrées, quelques millisecondes).
    pub fn embedded() -> &'static QuestIndex {
        static INDEX: OnceLock<QuestIndex> = OnceLock::new();
        INDEX.get_or_init(|| Self::from_json(QUESTS_JSON))
    }

    /// Construit l'index depuis le texte du fichier. Une ligne illisible est ignorée.
    pub fn from_json(text: &str) -> Self {
        let rows: Vec<serde_json::Value> = serde_json::from_str(text).unwrap_or_else(|err| {
            tracing::error!(%err, "référentiel des quêtes illisible");
            Vec::new()
        });
        let mut index = Self::default();
        for row in rows {
            let Some(entry) = parse_row(&row) else {
                continue;
            };
            index.by_id.insert(entry.id, index.entries.len());
            index.entries.push(entry);
        }
        index
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, id: i64) -> Option<&QuestEntry> {
        self.by_id.get(&id).map(|&i| &self.entries[i])
    }

    /// Les entrées dont le nom ou les catégories contiennent la requête (sans accents ni casse),
    /// les exploits d'un côté, les quêtes de l'autre. Les correspondances sur le nom passent
    /// avant celles sur la catégorie ; chaque groupe est trié par nom.
    pub fn search(&self, query: &str, exploits: bool, limit: usize) -> Vec<&QuestEntry> {
        let needle = normalize_wakfu_name(query);
        if needle.chars().count() < 2 {
            return Vec::new();
        }
        let mut by_name = Vec::new();
        let mut by_path = Vec::new();
        for entry in &self.entries {
            if entry.kind.is_exploit() != exploits {
                continue;
            }
            if entry.normalized.contains(&needle) {
                by_name.push(entry);
            } else if normalize_wakfu_name(&entry.path).contains(&needle) {
                by_path.push(entry);
            }
        }
        let by_name_key = |a: &&QuestEntry, b: &&QuestEntry| {
            a.normalized.cmp(&b.normalized).then(a.id.cmp(&b.id))
        };
        by_name.sort_by(by_name_key);
        by_path.sort_by(by_name_key);
        by_name.extend(by_path);
        by_name.truncate(limit);
        by_name
    }
}

fn parse_row(row: &serde_json::Value) -> Option<QuestEntry> {
    let row = row.as_array()?;
    let id = row.first()?.as_i64()?;
    let name = row.get(1)?.as_str()?.to_string();
    let kind = QuestKind::parse(row.get(2)?.as_str()?)?;
    let icon_id = row.get(3).and_then(serde_json::Value::as_i64);
    let path = row.get(4).and_then(serde_json::Value::as_str).unwrap_or("");
    let flags = row.get(5).and_then(serde_json::Value::as_i64).unwrap_or(0);
    let icon = match icon_id {
        Some(n) if flags & FLAG_EMBEDDED_ICON != 0 => QuestIcon::Embedded(n),
        Some(n) => QuestIcon::Remote(n),
        None => QuestIcon::None,
    };
    Some(QuestEntry {
        id,
        normalized: normalize_wakfu_name(&name),
        name,
        kind,
        icon,
        path: path.to_string(),
        hidden: flags & FLAG_HIDDEN != 0,
    })
}

/// Les numéros des icônes embarquées, pour les précharger.
pub const EMBEDDED_ICONS: &[i64] = &[5194, 5196, 5712, 5728, 5735, 5814, 5816];

/// Les icônes embarquées (`assets/quest-icons/`), celles que wakassets ne sert pas.
pub fn embedded_icon(icon_id: i64) -> Option<&'static [u8]> {
    Some(match icon_id {
        5194 => include_bytes!("../../../assets/quest-icons/5194.png"),
        5196 => include_bytes!("../../../assets/quest-icons/5196.png"),
        5712 => include_bytes!("../../../assets/quest-icons/5712.png"),
        5728 => include_bytes!("../../../assets/quest-icons/5728.png"),
        5735 => include_bytes!("../../../assets/quest-icons/5735.png"),
        5814 => include_bytes!("../../../assets/quest-icons/5814.png"),
        5816 => include_bytes!("../../../assets/quest-icons/5816.png"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_referentiel_des_quetes_se_charge_en_entier() {
        let index = QuestIndex::embedded();
        assert!(index.len() > 3000, "{} entrées", index.len());
    }

    /// Ancrages relevés dans un vrai `wakfu.log` (2026-11-29/30).
    #[test]
    fn ancrages_reels() {
        let index = QuestIndex::embedded();
        let larmes = index.get(3874).unwrap();
        assert_eq!(larmes.name, "Récupération de larmes");
        assert_eq!(larmes.kind, QuestKind::Repeatable);
        assert_eq!(larmes.icon, QuestIcon::Remote(1));
        let donjon = index.get(1391).unwrap();
        assert_eq!(donjon.name, "Terminer un Donjon");
        // Le nom gabarit de l'Almanax est remplacé par sa catégorie.
        assert_eq!(index.get(5259).unwrap().name, "Almanax");
        let emissaire = index.get(5833).unwrap();
        assert_eq!(emissaire.kind, QuestKind::Exploit);
        assert_eq!(emissaire.icon, QuestIcon::Embedded(5814));
    }

    #[test]
    fn toute_icone_embarquee_existe() {
        for entry in &QuestIndex::embedded().entries {
            if let QuestIcon::Embedded(n) = entry.icon {
                assert!(embedded_icon(n).is_some(), "icône {n} absente");
            }
        }
    }

    #[test]
    fn la_recherche_ignore_accents_et_separe_les_exploits() {
        let index = QuestIndex::embedded();
        let quests = index.search("recuperation de larmes", false, 50);
        assert!(quests.iter().any(|q| q.id == 3874));
        assert!(quests.iter().all(|q| !q.kind.is_exploit()));
        let exploits = index.search("troolhunter", true, 50);
        assert!(!exploits.is_empty());
        assert!(exploits.iter().all(|q| q.kind.is_exploit()));
        assert!(index.search("r", false, 50).is_empty());
    }

    #[test]
    fn la_recherche_trouve_aussi_par_zone() {
        let index = QuestIndex::embedded();
        let frigost = index.search("frigost", false, 500);
        assert!(!frigost.is_empty());
    }
}
