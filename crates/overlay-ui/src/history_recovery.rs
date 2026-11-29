//! **« Récupérer mon historique en ligne »** (2026-11-28, `docs/plan-historique-local.md` §8) —
//! bouton de l'onglet « À propos » des Options, **jusqu'à la fin de la période d'import (janvier
//! 2027)** : ce module disparaît avec lui.
//!
//! Le geste ne demande aucun compte à l'overlay : un clic ouvre le navigateur sur la page
//! d'appairage du site (`overlay_sync::pair_and_wait`), où l'on se connecte (Discord) et valide.
//! Le jeton obtenu ne sert qu'à cette récupération et n'est jamais enregistré :
//!
//! 1. identifiant du compte (`GET /api/v1/auth/me`) ;
//! 2. si `local-settings.json` n'existe pas encore, recopie unique des réglages du compte
//!    (`GET /api/v1/settings`, `background::import_account_settings`), confiée au thread Engine
//!    ([`connect_engine`]) ;
//! 3. import des quatre historiques dans la base locale (`background::import_history`), sans
//!    doublon — un second clic ne double rien ;
//! 4. `POST /api/v1/history/imported` : le site note que ce compte a récupéré son historique
//!    (colonne `users.history_imported`), pour que le mainteneur sache qui prévenir avant
//!    l'arrêt du serveur ;
//! 5. la session ouverte pour l'occasion est effacée côté serveur
//!    (`DELETE /api/v1/auth/native/session`), et le jeton oublié. Une session laissée dans le
//!    trousseau par une version antérieure est effacée de même
//!    (`background::forget_stored_session_if_any`) : aucune ne persiste après le geste.
//!
//! C'est, depuis le 2026-11-29, la seule connexion que l'overlay ouvre lui-même : il démarre sans
//! compte et n'en garde aucun.
//!
//! L'état ([`RecoveryState`]) vit dans un `static` : l'onglet le relit à chaque frame, sans canal
//! ni réveil de l'hôte (il redemande une frame tant que la récupération est en cours).

use std::sync::{mpsc, Mutex, OnceLock};

use crate::engine_thread::{AccountSettingsImport, EngineCommand};

/// Vers le thread Engine, pour la recopie des réglages du compte — posé par l'hôte au démarrage
/// ([`connect_engine`]). Sans lui (tests, hôte qui ne l'a pas posé), la recopie est sautée.
static ENGINE: OnceLock<Mutex<mpsc::Sender<EngineCommand>>> = OnceLock::new();

/// Donne au module le canal du thread Engine — à appeler une fois par l'hôte, au démarrage.
pub fn connect_engine(tx: mpsc::Sender<EngineCommand>) {
    let _ = ENGINE.set(Mutex::new(tx));
}

/// Recopie unique des réglages du compte, si `local-settings.json` n'existe pas encore. Un échec
/// n'arrête pas la récupération de l'historique : seul l'historique est l'objet du geste.
fn copy_account_settings(token: &str) {
    let Some(engine) = ENGINE.get() else {
        return;
    };
    match crate::background::import_account_settings(token) {
        AccountSettingsImport::AlreadyLocal | AccountSettingsImport::Failed => {}
        import => {
            if let Ok(tx) = engine.lock() {
                let _ = tx.send(EngineCommand::AccountSettings(import));
            }
        }
    }
}

/// Où en est la récupération, tel que l'onglet l'affiche.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RecoveryState {
    /// Rien n'a été lancé depuis le démarrage.
    #[default]
    Idle,
    /// Le navigateur est ouvert sur la page d'appairage ; `code` est celui qu'elle affiche (vide
    /// tant que le site ne l'a pas rendu).
    Pairing { code: String },
    /// Le jeton est obtenu, les pages arrivent.
    Importing { pages: u32 },
    /// Fini sans erreur.
    Done { inserted: usize, present: usize },
    /// Échec, avec la phrase à afficher.
    Failed(String),
}

impl RecoveryState {
    /// Une récupération tourne : le bouton est inactif.
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Pairing { .. } | Self::Importing { .. })
    }
}

static STATE: Mutex<RecoveryState> = Mutex::new(RecoveryState::Idle);

/// L'état courant.
pub fn state() -> RecoveryState {
    STATE
        .lock()
        .map(|state| state.clone())
        .unwrap_or(RecoveryState::Idle)
}

fn set(next: RecoveryState) {
    if let Ok(mut state) = STATE.lock() {
        *state = next;
    }
}

/// Lance la récupération sur un thread, sauf si une autre tourne déjà.
pub fn start() {
    {
        let Ok(mut state) = STATE.lock() else {
            return;
        };
        if state.is_running() {
            return;
        }
        *state = RecoveryState::Pairing {
            code: String::new(),
        };
    }
    tracing::info!(">>> Récupérer mon historique en ligne.");
    let spawned = std::thread::Builder::new()
        .name("overlay-history-recovery".into())
        .spawn(|| {
            let next = match run() {
                Ok(total) => {
                    tracing::info!(
                        ajoutes = total.inserted,
                        deja_la = total.present,
                        "[récupération] historique en ligne récupéré"
                    );
                    RecoveryState::Done {
                        inserted: total.inserted,
                        present: total.present,
                    }
                }
                Err(message) => {
                    tracing::warn!("[récupération] {message}");
                    RecoveryState::Failed(message)
                }
            };
            set(next);
        });
    if spawned.is_err() {
        set(RecoveryState::Failed(
            "Impossible de lancer la récupération.".to_string(),
        ));
    }
}

fn run() -> Result<overlay_history::import::PageReport, String> {
    use overlay_sync::SyncError;
    let token = overlay_sync::pair_and_wait(
        |handle| {
            set(RecoveryState::Pairing {
                code: handle.pairing_code.clone(),
            })
        },
        || false,
    )
    .map_err(|err| match err {
        SyncError::PairingExpired => {
            "La connexion n'a pas été validée à temps : relancez la récupération.".to_string()
        }
        other => format!("Connexion au site impossible ({other})."),
    })?;
    let result = import_with(&token);
    // La session ouverte pour l'occasion ne sert plus : effacée côté serveur, le jeton oublié.
    if let Err(err) = overlay_sync::client::delete_native_session(&token) {
        tracing::debug!(%err, "[récupération] session non effacée (elle expirera seule)");
    }
    // Une session d'une version antérieure n'a plus de raison d'être non plus, une fois
    // l'historique recopié.
    if result.is_ok() {
        crate::background::forget_stored_session_if_any();
    }
    result
}

fn import_with(token: &str) -> Result<overlay_history::import::PageReport, String> {
    let uid = overlay_sync::client::fetch_account_id(token)
        .map_err(|err| format!("Compte introuvable ({err})."))?;
    copy_account_settings(token);
    set(RecoveryState::Importing { pages: 0 });
    let total = crate::background::import_history(&uid, token, |pages| {
        set(RecoveryState::Importing { pages })
    })?;
    crate::background::report_history_imported(&uid, token).map_err(|err| {
        format!(
            "Historique récupéré, mais le site n'a pas pu le noter ({err}) : relancez la \
             récupération plus tard, rien ne sera doublé."
        )
    })?;
    Ok(total)
}
