//! **Réglages locaux** (2026-11-29, `docs/plan-historique-local.md` §9) — le roster de
//! personnages, le profil d'alertes de ramassage et les recherches de chat, enregistrés sur le
//! poste dans `local-settings.json`.
//!
//! Jusque-là, ces trois réglages ne vivaient **que sur le compte web** : l'overlay les relisait à
//! chaque connexion (`GET /api/v1/settings`) et réécrivait chaque modification de la fenêtre
//! Options (`PATCH /api/v1/settings`). Avec la fin du site applicatif, ils deviennent locaux, comme
//! le reste de la configuration. La liste suivie, elle, l'était déjà : elle vit dans les groupes
//! de `config.toml` (`overlay-ui`, `config::WatchlistGroupsConfig`).
//!
//! **Même forme que l'objet `data` du compte** (clés `roster`, `profile`, `chatFilters`) : les
//! lecteurs existants ([`Roster::from_settings_json`], [`AlertProfile::from_settings_json`],
//! [`chat_filters_from_account_data`]) relisent le fichier tel quel, et le compte se recopie en
//! local une seule fois sans conversion ([`LocalSettings::from_data`]). Du profil du compte, seuls
//! les trois champs d'alerte sont gardés ([`AlertProfile::settings_fields`]) — ni pseudo, ni avatar.
//!
//! Pas de tiers ici : le roster ne nomme que les personnages de l'utilisateur. Le fichier suit donc
//! la règle de `config.toml` — conservé à la déconnexion, effacé par « Supprimer les données
//! locales » avec le reste du dossier.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::chat_alert::{
    chat_filters_from_account_data, chat_filters_to_settings_json, ChatFilter,
};
use crate::profile::AlertProfile;
use crate::roster::{Roster, RosterIndex};

/// Nom du fichier, dans le dossier de données de l'overlay (à côté de `watchlist-counts.json`).
pub const FILE_NAME: &str = "local-settings.json";

#[cfg(not(test))]
const APP_NAME: &str = "wakfu-companion-overlay";
#[cfg(test)]
const APP_NAME: &str = "wakfu-companion-overlay-test";

/// Emplacement du fichier — voir [`FILE_NAME`].
pub fn default_path() -> PathBuf {
    crate::app_dirs::project_dirs(APP_NAME)
        .map(|dirs| dirs.data_dir().join(FILE_NAME))
        .unwrap_or_else(|| PathBuf::from(FILE_NAME))
}

/// Les trois réglages enregistrés — voir la doc de module.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalSettings {
    /// Le roster éditable (onglet « Personnages »).
    pub roster: Roster,
    /// Objets à son activé et réglages du toast (onglet « Alertes »).
    pub alerts: AlertProfile,
    /// Recherches de chat (onglet « Chat »).
    pub chat_filters: Vec<ChatFilter>,
}

impl Default for LocalSettings {
    /// Une installation neuve : un compte principal vide, les dix alertes d'origine, aucune
    /// recherche.
    fn default() -> Self {
        Self::from_data(&Value::Null)
    }
}

impl LocalSettings {
    /// Lit un objet de réglages — le fichier local, ou l'objet `data` du compte web recopié une
    /// dernière fois. Une clé absente ou mal formée donne la valeur par défaut, jamais une erreur.
    pub fn from_data(data: &Value) -> Self {
        Self {
            roster: Roster::from_settings_json(data),
            alerts: AlertProfile::from_settings_json(data),
            chat_filters: chat_filters_from_account_data(data),
        }
    }

    /// L'objet écrit dans le fichier — relu par [`LocalSettings::from_data`].
    pub fn to_data(&self) -> Value {
        serde_json::json!({
            "roster": self.roster.settings_value(),
            "profile": self.alerts.settings_fields(),
            "chatFilters": chat_filters_to_settings_json(&self.chat_filters),
        })
    }

    /// L'index de lecture du roster, refait depuis sa forme éditable — les deux ne peuvent donc
    /// pas diverger (voir `crate::roster`, doc de module).
    pub fn roster_index(&self) -> RosterIndex {
        RosterIndex::from_settings_json(
            &serde_json::json!({ "roster": self.roster.settings_value() }),
        )
    }

    /// Le fichier relu — `None` s'il n'existe pas encore (ou s'il est illisible) : c'est ainsi
    /// qu'on sait que les réglages du compte web n'ont pas encore été recopiés.
    pub fn load_from(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let data: Value = serde_json::from_str(&text).ok()?;
        Some(Self::from_data(&data))
    }

    /// Écrit le fichier — dans un fichier voisin d'abord, renommé ensuite : une coupure en pleine
    /// écriture ne laisse jamais un fichier tronqué, qui ferait repartir des réglages par défaut.
    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.to_data()).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat_alert::ChatFilterScope;
    use crate::model::ChatChannel;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("wco-local-settings-{}-{name}", std::process::id()))
            .join(FILE_NAME)
    }

    #[test]
    fn un_fichier_absent_n_est_pas_des_reglages_par_defaut() {
        // `None`, pas `Some(défaut)` : c'est ce qui déclenche la recopie du compte web.
        assert!(LocalSettings::load_from(&temp_path("absent")).is_none());
    }

    #[test]
    fn le_compte_web_se_recopie_sans_pseudo_ni_avatar() {
        let data = serde_json::json!({
            "roster": [{
                "id": "acc-1", "label": "", "isDefault": true, "gameServer": "pandora",
                "characters": [{ "name": "Oumbra", "className": "sram", "gender": "m" }],
            }],
            "profile": {
                "pseudo": "Oumbra", "avatarIndex": 12,
                "soundItems": [], "alertDurationSeconds": 7.0, "alertManualClose": true,
            },
            "chatFilters": [{ "text": "gelano", "channel": "commerce" }],
            "watchlist": [],
        });
        let reglages = LocalSettings::from_data(&data);
        let ecrit = reglages.to_data();
        assert_eq!(ecrit["roster"], data["roster"]);
        assert!(ecrit["profile"].get("pseudo").is_none());
        assert!(ecrit["profile"].get("avatarIndex").is_none());
        assert_eq!(ecrit["profile"]["alertManualClose"], true);
        assert_eq!(
            ecrit["chatFilters"],
            serde_json::json!([{ "text": "gelano", "channel": "commerce" }])
        );
        assert!(ecrit.get("watchlist").is_none());
        assert_eq!(
            reglages
                .roster_index()
                .find("oumbra")
                .map(|c| c.class_name.as_str()),
            Some("sram")
        );
    }

    #[test]
    fn un_aller_retour_par_le_fichier_rend_les_memes_reglages() {
        let path = temp_path("aller-retour");
        let mut reglages = LocalSettings::default();
        reglages.alerts.manual_close = true;
        reglages.alerts.add("Gelée bleue", Some(42));
        reglages.chat_filters.push(
            ChatFilter::new(ChatFilterScope::Channel(ChatChannel::Commerce), "gelano").unwrap(),
        );
        reglages.save_to(&path).unwrap();
        assert_eq!(LocalSettings::load_from(&path), Some(reglages));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
