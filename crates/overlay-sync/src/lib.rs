//! La brique réseau de l'overlay : mise à jour signée (`update`), téléchargement des icônes
//! (`client::icon_urls`, `icon_cache.rs`, chez GitHub) et, **le temps de la période d'import**
//! (jusqu'en janvier 2027, `docs/plan-historique-local.md` §8-§9), la connexion au compte par
//! appairage (`pairing.rs`, `token_store.rs`) et la lecture de l'historique en ligne.
//!
//! Retirés le 2026-11-29 : la file d'envoi de l'historique (`queue.rs`, l'historique est local dans
//! `history.sqlite3`) et la synchronisation des réglages (`PATCH /api/v1/settings`). Le catalogue,
//! les recettes, les donjons et les serveurs de jeu sont embarqués depuis le 2026-11-27
//! (`overlay_engine::referentiel`).

pub mod client;
pub mod icon_cache;
pub mod pairing;
pub mod token_store;
pub mod update;

pub use client::{fetch_account_id, fetch_account_settings_data, fetch_history_page};
pub use pairing::{pair_and_wait, PairingHandle};

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("erreur réseau : {0}")]
    Network(String),
    /// Réponse non 2xx. `code` est le champ `code` du corps JSON d'erreur quand le serveur en pose
    /// un (`browser_session_required`, `rate_limited`…), repris au journal.
    #[error("réponse HTTP {status} inattendue pour {path}{}", code.as_deref().map(|c| format!(" ({c})")).unwrap_or_default())]
    Http {
        status: u16,
        path: String,
        code: Option<String>,
    },
    #[error("réponse JSON invalide : {0}")]
    Json(String),
    #[error("l'appairage a expiré avant confirmation")]
    PairingExpired,
    /// Attente abandonnée à la demande de l'utilisateur (voir `pair_and_wait`) — pas un échec à
    /// afficher en rouge : la fenêtre de connexion revient simplement à son état « non connecté ».
    #[error("appairage annulé")]
    PairingCancelled,
    #[error("erreur d'accès au trousseau/fichier de jeton : {0}")]
    TokenStore(String),
}
