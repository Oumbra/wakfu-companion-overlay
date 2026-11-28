//! **Threads de fond partagés par les deux binaires** (2026-09-14) : compte (`spawn_auth_thread`),
//! référentiel embarqué (`spawn_referentiel_thread`), historique local (`spawn_history_thread`) et
//! mise à jour (`spawn_update_thread`). Ils vivaient dans `main.rs` (Windows) depuis les lots
//! L3-L5 ; rien n'y dépend de l'OS — `std::thread`, `mpsc`, `ArcSwap`, `overlay_sync` et un
//! `EventLoopProxy` — et le binaire Linux (`bin/wakfu-companion-overlay-x11.rs`) en a besoin depuis
//! que la fenêtre de connexion lui est portée (§9.1 undecies du plan).
//!
//! **Le thread Sync a été retiré le 2026-11-29** (`docs/plan-historique-local.md` §9) : il vidait
//! la file d'envoi de l'historique vers le site et répliquait les compteurs de Suivi
//! (`PATCH /api/v1/settings`). L'historique est local (`history.sqlite3`) et les réglages aussi
//! (`local-settings.json`, `config.toml`) ; la connexion ne sert plus qu'à l'import de
//! l'historique en ligne, le temps de la période d'import.
//!
//! Chacun signale au [`crate::startup::StartupProgress`] partagé la fin de son chargement initial,
//! ce qui fait tomber l'écran de chargement de la fenêtre de connexion (voir `panels::login`).

use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use arc_swap::ArcSwap;
use overlay_engine::{CatalogIndex, DungeonIndex};

use winit::event_loop::EventLoopProxy;

use crate::engine_thread::{AccountSettingsImport, EngineCommand};
use crate::render_content::{AuthCommand, AuthFailure, AuthStatus, UserEvent};
use crate::startup::StartupProgress;

/// Thread Référentiel (2026-11-27, `docs/plan-historique-local.md` §4) : construit les index du
/// référentiel **embarqué** (`overlay_engine::referentiel`) — objets, monstres, recettes, donjons —
/// puis les publie. Hors du main thread : c'est ~1 Mo de JSON à analyser au lancement.
///
/// Remplace les anciens threads Catalogue et Donjons, qui interrogeaient l'API du site
/// (`GET /api/v1/catalog/*`, `/dungeons`) derrière un cache disque et un repli embarqué daté :
/// le référentiel suit désormais les releases, il n'y a plus ni réseau, ni cache, ni repli, ni
/// session à attendre.
///
/// Le MÊME `Arc<ArcSwap<CatalogIndex>>` est relayé au thread Engine (voir `spawn_engine_thread`,
/// `Engine::set_catalog`) : il y sert de garde-fou `hostIsKnownMonsterName` (`quickjs_engine.rs`)
/// contre un vrai monstre qui se révèle (mimique, brèche) confondu à tort avec une invocation.
pub fn spawn_referentiel_thread(
    catalog: Arc<ArcSwap<CatalogIndex>>,
    dungeons: Arc<ArcSwap<DungeonIndex>>,
    startup: Arc<StartupProgress>,
    proxy: EventLoopProxy<UserEvent>,
) {
    thread::Builder::new()
        .name("overlay-referentiel".into())
        .spawn(move || {
            let started = Instant::now();
            let referentiel = overlay_engine::referentiel::load();
            tracing::info!(
                elapsed_ms = started.elapsed().as_millis() as u64,
                "référentiel embarqué chargé"
            );
            catalog.store(Arc::new(referentiel.catalog));
            dungeons.store(Arc::new(referentiel.dungeons));
            crate::panels::history::publish_monster_families(referentiel.monster_families);
            startup.mark_catalog();
            startup.mark_dungeons();
            let _ = proxy.send_event(UserEvent::NewSnapshot);
            let _ = proxy.send_event(UserEvent::StartupProgress);
            crate::local_data::remove_obsolete_caches();
        })
        .expect("échec de création du thread Référentiel");
}

/// Thread Historique (2026-11-27, `docs/plan-historique-local.md` §6.2) : écrit dans
/// `data/history.sqlite3` (`overlay_history`) chaque lot d'événements que le thread moteur lui
/// relaie — combats, achats, échanges, pactes —, puis rattache les salles de donjon à leur run et
/// classe les combats. Idempotent : le rattrapage de tout `wakfu.log` à chaque lancement réécrit
/// les mêmes événements sans rien ajouter.
///
/// Rend l'émetteur à confier au thread moteur (`EngineHandles::history`).
///
/// **La base n'est ouverte que le temps d'écrire un lot**, puis refermée : un fichier SQLite
/// ouvert ne peut pas être supprimé sous Windows, et « Supprimer les données locales »
/// (`local_data::purge`) doit pouvoir emporter l'historique avec le reste du dossier. Les lots
/// arrivent au rythme des fins de combat : l'ouverture (quelques millisecondes) ne pèse rien, et
/// les lots en attente sont fusionnés en une seule écriture.
///
/// Les recalculs ont besoin du référentiel : le premier lot (le rattrapage du log, au lancement)
/// attend qu'il soit chargé (`spawn_referentiel_thread`, ~40 ms), cinq secondes au plus.
///
/// Best-effort, comme le reste des threads de fond : un échec d'écriture est journalisé, l'overlay
/// continue ; le prochain lancement réécrira ce que le log contient encore.
pub fn spawn_history_thread(
    catalog: Arc<ArcSwap<CatalogIndex>>,
    dungeons: Arc<ArcSwap<DungeonIndex>>,
) -> mpsc::Sender<Vec<overlay_engine::SyncEvent>> {
    let (tx, rx) = mpsc::channel::<Vec<overlay_engine::SyncEvent>>();
    thread::Builder::new()
        .name("overlay-history".into())
        .spawn(move || {
            let path = match overlay_history::HistoryStore::default_path() {
                Ok(path) => path,
                Err(err) => {
                    tracing::warn!(%err, "historique local indisponible");
                    return;
                }
            };
            while let Ok(first) = rx.recv() {
                let mut events = first;
                while let Ok(more) = rx.try_recv() {
                    events.extend(more);
                }
                wait_for_referentiel(&catalog);
                let catalog = catalog.load();
                let dungeons = dungeons.load();
                let started = Instant::now();
                let result = overlay_history::HistoryStore::open(&path).and_then(|mut store| {
                    store.record(
                        &events,
                        overlay_history::Referentiels {
                            catalog: &catalog,
                            dungeons: &dungeons,
                        },
                    )
                });
                match result {
                    Ok(report) => tracing::debug!(
                        evenements = events.len(),
                        combats = report.fights_inserted,
                        achats = report.purchases_inserted,
                        echanges = report.trades_inserted,
                        pactes = report.pacts_inserted,
                        rattaches = report.dungeon_attached,
                        elapsed_ms = started.elapsed().as_millis() as u64,
                        "historique local écrit"
                    ),
                    Err(err) => tracing::warn!(%err, "écriture de l'historique local impossible"),
                }
            }
        })
        .expect("échec de création du thread Historique");
    tx
}

/// Attend que le thread Référentiel ait publié le catalogue — voir `spawn_history_thread`.
fn wait_for_referentiel(catalog: &ArcSwap<CatalogIndex>) {
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    while catalog.load().is_empty() && Instant::now() < deadline {
        thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// **Boucle de retentative** (2026-09-01, retour utilisateur : appairage en échec — 405 côté
/// serveur — sans aucun moyen de retenter sans relancer tout le logiciel) : une tentative échouée
/// publie `AuthStatus::Disconnected` plutôt que de laisser le thread mourir — la fenêtre de
/// connexion (`panels::login`) en déduit son écran, et ses boutons poussent `AuthCommand::Retry`
/// dans `command_rx` pour reprendre cette boucle.
///
/// **Plus d'appairage spontané (2026-09-14, §9.1 undecies du plan).** Au démarrage, seul un jeton
/// déjà stocké est essayé ; sans jeton (ou jeton refusé), le thread publie l'état neutre
/// `Disconnected { failure: None }` et attend — le navigateur ne s'ouvre que sur « Se
/// connecter », jamais tout seul au lancement. C'est `pair_if_needed`, vrai seulement après un
/// `Retry` explicite. Un échec réseau sur un jeton stocké le CONSERVE (voir `attempt_connect`) :
/// un lancement hors ligne ne doit pas effacer une session valide.
///
/// **Déconnexion volontaire** (2026-09-02, §14 point 3 du plan) : une connexion réussie ne fait
/// PAS terminer le thread — il reste à l'écoute de `command_rx` pour traiter un
/// `AuthCommand::Disconnect` (bouton « Déconnecter » de la fenêtre Options ou de l'icône de zone
/// de notification) tant que le compte reste lié. Un `Disconnect` efface le jeton
/// (`token_store::clear_token`), notifie le thread Engine (`EngineCommand::Disconnect`),
/// republie l'état neutre, puis attend un `Retry`. Chaque commande hors de son état pertinent est
/// silencieusement ignorée.
///
/// **Annulation d'un appairage** : pendant `pair_and_wait`, le thread ne lit pas `command_rx`
/// ici mais par la fermeture `should_cancel` — `CancelPairing` (lien de la fenêtre) ou
/// `Disconnect` (menu de zone de notification) y valent abandon, retour à l'état neutre.
pub fn spawn_auth_thread(
    settings_tx: mpsc::Sender<EngineCommand>,
    status: Arc<ArcSwap<AuthStatus>>,
    command_rx: mpsc::Receiver<AuthCommand>,
    proxy: EventLoopProxy<UserEvent>,
) {
    thread::Builder::new()
        .name("overlay-auth".into())
        .spawn(move || {
            let mut pair_if_needed = false;
            loop {
                status.store(Arc::new(AuthStatus::Connecting));
                let _ = proxy.send_event(UserEvent::AuthStatusChanged);

                let result = attempt_connect(
                    pair_if_needed,
                    &settings_tx,
                    &status,
                    &command_rx,
                    &proxy,
                );

                let mut connected = result.is_ok();
                status.store(Arc::new(match result {
                    Ok(()) => AuthStatus::Connected,
                    Err(AttemptEnd::Idle) => AuthStatus::Disconnected { failure: None },
                    Err(AttemptEnd::Failed(failure)) => AuthStatus::Disconnected {
                        failure: Some(failure),
                    },
                }));
                let _ = proxy.send_event(UserEvent::AuthStatusChanged);

                // Attend la commande qui justifie de reprendre la boucle externe : `Retry`
                // seulement si PAS déjà connecté, jamais de nouvelle tentative automatique.
                loop {
                    match command_rx.recv() {
                        Ok(AuthCommand::Retry) if !connected => {
                            pair_if_needed = true;
                            break;
                        }
                        Ok(AuthCommand::Disconnect) if connected => {
                            // **Le serveur d'abord, le disque ensuite** (2026-09-18, constat C5) :
                            // c'est le jeton qui désigne la session à effacer côté serveur, et
                            // `clear_token` le fait disparaître. L'ordre inverse laisserait une
                            // session valide en base sans plus aucun moyen de la nommer.
                            crate::local_data::revoke_server_session();
                            overlay_sync::token_store::clear_token();
                            let _ = settings_tx.send(EngineCommand::Disconnect);
                            connected = false;
                            status.store(Arc::new(AuthStatus::Disconnected { failure: None }));
                            let _ = proxy.send_event(UserEvent::AuthStatusChanged);
                            tracing::info!(
                                "[compte] déconnecté — jeton effacé, retour à la fenêtre de connexion."
                            );
                            // **Les données locales à tiers partent avec le compte** (2026-09-18,
                            // constat C5 de `docs/analyse-rgpd.md`) : combats en cours, récap
                            // de session, gabarits de tour, et le contenu des journaux. APRÈS la
                            // commande ci-dessus, jamais avant : le moteur oublie sa session sur
                            // `EngineCommand::Disconnect` (`forget_session`) — purger d'abord le
                            // laisserait réécrire ce qu'il tient encore en mémoire. Le récap, lui,
                            // appartient à l'hôte, qui l'efface en voyant le statut changer
                            // (`recap_session::RecapSession::purge`).
                            let _ = crate::local_data::purge(crate::local_data::Scope::OnDisconnect);
                        }
                        Ok(_) => continue, // commande sans effet dans l'état courant — ignorée
                        Err(_) => return,  // App fermée (canal fermé avec l'émetteur) — rien à faire.
                    }
                }
            }
        })
        .expect("échec de création du thread Auth");
}

/// Comment une tentative de connexion s'est terminée sans compte lié — voir `attempt_connect`.
enum AttemptEnd {
    /// Rien à reprocher à personne : pas de jeton et pas de « Se connecter » encore, jeton refusé
    /// par le serveur (session révoquée), ou appairage annulé. La fenêtre de connexion montre son
    /// écran d'accueil.
    Idle,
    /// La tentative a échoué pour une raison à montrer (serveur injoignable, appairage expiré…).
    Failed(AuthFailure),
}

/// Titre court + détail technique d'un échec, pour la fenêtre de connexion — `step` dit ce que
/// l'overlay faisait (« la validation de la session », « l'appairage »…). Jamais le jeton dans le
/// détail (§10 du plan) : `SyncError` ne le porte pas.
fn auth_failure(err: &overlay_sync::SyncError, step: &str) -> AuthFailure {
    use overlay_sync::SyncError;
    let headline = match err {
        SyncError::Network(_) => "Serveur injoignable",
        SyncError::Http { .. } => "Réponse inattendue du serveur",
        SyncError::Json(_) => "Réponse illisible du serveur",
        SyncError::PairingExpired => "Appairage expiré",
        SyncError::PairingCancelled => "Appairage annulé",
        SyncError::TokenStore(_) => "Stockage de la session impossible",
    };
    AuthFailure {
        headline: headline.to_string(),
        detail: format!("{step} — {err}"),
    }
}

/// Âge au-delà duquel un jeton natif stocké est **renouvelé au démarrage** (voir
/// [`rotate_token_if_due`]) — 7 jours, contre 30 de validité glissante : un jeton copié n'ouvre
/// donc plus rien une semaine plus tard, sans que l'utilisateur ait rien à faire, et un poste
/// lancé chaque jour n'appelle la route qu'une fois par semaine.
const TOKEN_ROTATION_AGE: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);

/// **Renouvelle le jeton s'il a plus de [`TOKEN_ROTATION_AGE`]** — ou si son âge est inconnu
/// (sauvegardé avant que la date ne soit tenue, 2026-09-19) — et rend le jeton à utiliser pour la
/// suite de la session (`POST /api/v1/auth/native/session`, constat C5 de `docs/analyse-rgpd.md`
/// §3.5 ; côté serveur, `server/auth/pairing.ts::rotateNativeSession`).
///
/// Appelé **entre** la validation du jeton stocké (`GET /api/v1/auth/me` réussi) et la recopie
/// des réglages et l'import, qui reçoivent ainsi le nouveau d'emblée ; tout le reste
/// (`local_data`) relit le trousseau à chaque appel. La grâce de 5 min laissée à l'ancien jeton
/// n'a donc rien à couvrir ici que d'éventuelles requêtes déjà parties.
///
/// **Le nouveau jeton est persisté AVANT d'être utilisé**, et un échec n'est jamais une
/// déconnexion : la route absente (déploiement pas encore à jour), un 401 ou une panne réseau
/// laissent l'ancien jeton en place, qui vient d'être accepté — ce n'est pas lui qui est en cause.
/// Si le serveur a répondu mais que la sauvegarde échoue, le nouveau jeton sert quand même pour
/// cette session (l'ancien meurt dans 5 min) ; il sera redemandé au prochain lancement, comme
/// après n'importe quel échec de `save_token`.
fn rotate_token_if_due(token: String) -> String {
    match overlay_sync::token_store::token_age() {
        Some(age) if age < TOKEN_ROTATION_AGE => {
            tracing::debug!(
                age_days = age.as_secs() / 86_400,
                "[compte] jeton natif récent, pas de rotation"
            );
            return token;
        }
        Some(age) => tracing::info!(
            age_days = age.as_secs() / 86_400,
            "[compte] jeton natif de plus de 7 jours — renouvellement."
        ),
        None => {
            tracing::info!("[compte] date d'émission du jeton natif inconnue — renouvellement.")
        }
    }
    match overlay_sync::client::rotate_native_session(&token) {
        Ok(rotated) => {
            if let Err(err) = overlay_sync::token_store::save_token(&rotated.token) {
                tracing::warn!(
                    "[compte] nouveau jeton natif non sauvegardé ({err}) — utilisé pour cette session, sera redemandé au prochain lancement."
                );
            }
            tracing::info!(
                expires_at = %rotated.expires_at,
                previous_valid_until = %rotated.previous_token_valid_until,
                "[compte] jeton natif renouvelé — l'ancien n'est plus accepté que quelques minutes."
            );
            rotated.token
        }
        Err(err) => {
            tracing::warn!(
                "[compte] renouvellement du jeton natif impossible ({err}) — jeton actuel conservé, prochaine tentative au prochain lancement."
            );
            token
        }
    }
}

/// Une tentative complète de connexion au compte : jeton déjà stocké et encore valide, sinon —
/// et seulement si `pair_if_needed` — nouvel appairage. `Ok(())` si le compte a répondu
/// (`GET /api/v1/auth/me`) ; sinon `AttemptEnd` dit si c'est un échec à afficher ou un simple état
/// neutre (voir sa doc).
///
/// **Le jeton se valide par `GET /api/v1/auth/me` depuis le 2026-11-29** — c'était
/// `GET /api/v1/settings`, qui disparaît avec la synchronisation des réglages : un overlay qui en
/// dépendrait ne pourrait plus se connecter une fois la route retirée du site.
///
/// **Le jeton n'est effacé que sur refus du serveur** (401/403) : un serveur injoignable garde la
/// session pour la prochaine tentative (« Réessayer », ou le prochain lancement). `status`/`proxy`
/// servent uniquement à publier `AuthStatus::PairingStarted` dès que le code est connu ;
/// `spawn_auth_thread` publie lui-même `Connecting`/`Connected`/`Disconnected` autour de l'appel.
fn attempt_connect(
    pair_if_needed: bool,
    settings_tx: &mpsc::Sender<EngineCommand>,
    status: &Arc<ArcSwap<AuthStatus>>,
    command_rx: &mpsc::Receiver<AuthCommand>,
    proxy: &EventLoopProxy<UserEvent>,
) -> Result<(), AttemptEnd> {
    use overlay_sync::SyncError;

    if let Some(token) = overlay_sync::token_store::load_token() {
        match overlay_sync::client::fetch_account_id(&token) {
            Ok(uid) => {
                tracing::info!("[compte] connecté avec le jeton natif déjà connu.");
                // Jeton validé : le moment de le renouveler (voir `rotate_token_if_due`) — la
                // suite reçoit celui qui vaut pour la session.
                let token = rotate_token_if_due(token);
                account_ready(&uid, &token, settings_tx);
                return Ok(());
            }
            Err(SyncError::Http {
                status: 401 | 403, ..
            }) => {
                tracing::warn!(
                    "[compte] jeton natif refusé par le serveur — session révoquée ou expirée, nouvel appairage nécessaire."
                );
                overlay_sync::token_store::clear_token();
                if !pair_if_needed {
                    return Err(AttemptEnd::Idle);
                }
            }
            Err(err) => {
                tracing::warn!(
                    "[compte] validation du jeton natif impossible ({err}) — jeton conservé, nouvelle tentative sur « Réessayer »."
                );
                return Err(AttemptEnd::Failed(auth_failure(
                    &err,
                    "GET /api/v1/auth/me",
                )));
            }
        }
    } else if !pair_if_needed {
        tracing::info!(
            "[compte] aucun jeton natif stocké — en attente de « Se connecter » dans la fenêtre de connexion."
        );
        return Err(AttemptEnd::Idle);
    }

    let should_cancel = || {
        matches!(
            command_rx.try_recv(),
            Ok(AuthCommand::CancelPairing | AuthCommand::Disconnect)
        )
    };
    let token = match overlay_sync::pair_and_wait(
        |handle| {
            tracing::info!("=== Connexion du compte ===");
            // **Le code d'appairage n'est PAS journalisé** (constat C6 de `docs/analyse-rgpd.md`) :
            // c'est un secret à usage unique, exploitable par quiconque lit le fichier pendant sa
            // fenêtre de validité. Il s'affiche dans la fenêtre de connexion
            // (`AuthStatus::PairingStarted`, juste en dessous) ; l'URL de vérification, sans
            // paramètre, suffit au diagnostic.
            tracing::info!(
                "Confirme l'appairage sur {} — le code est affiché dans la fenêtre de connexion.",
                handle.verification_url
            );
            status.store(Arc::new(AuthStatus::PairingStarted {
                pairing_code: handle.pairing_code.clone(),
                verification_url: handle.verification_url.clone(),
                expires_at: handle.expires_at,
            }));
            let _ = proxy.send_event(UserEvent::AuthStatusChanged);
        },
        should_cancel,
    ) {
        Ok(token) => token,
        Err(SyncError::PairingCancelled) => {
            tracing::info!("[compte] appairage annulé — retour à la fenêtre de connexion.");
            return Err(AttemptEnd::Idle);
        }
        Err(err) => {
            // Le détail précise la ROUTE en cause : « pair » a échoué avant même qu'un code
            // n'existe (aucun navigateur ne s'est ouvert), ou « poll » après coup.
            tracing::warn!("[compte] appairage non complété ({err}).");
            let step = if matches!(err, SyncError::PairingExpired) {
                "POST /api/v1/auth/native/poll"
            } else {
                "POST /api/v1/auth/native/pair"
            };
            return Err(AttemptEnd::Failed(auth_failure(&err, step)));
        }
    };

    if let Err(err) = overlay_sync::token_store::save_token(&token) {
        // `warn!` : un jeton non sauvegardé fait silencieusement recommencer l'appairage à chaque
        // lancement, ça DOIT être vu — jamais le jeton lui-même dans ce message (§10 du plan).
        tracing::warn!(
            "[compte] échec de sauvegarde du jeton natif ({err}) — sera redemandé au prochain lancement."
        );
    }
    match overlay_sync::client::fetch_account_id(&token) {
        Ok(uid) => {
            tracing::info!("[compte] connecté.");
            account_ready(&uid, &token, settings_tx);
            Ok(())
        }
        Err(err) => {
            tracing::warn!("[compte] identifiant du compte introuvable après appairage ({err}).");
            Err(AttemptEnd::Failed(auth_failure(
                &err,
                "GET /api/v1/auth/me après appairage",
            )))
        }
    }
}

/// Après CHAQUE connexion réussie (`attempt_connect`) : recopie les réglages du compte en local
/// s'ils ne le sont pas encore ([`import_account_settings`]), prévient le thread Engine
/// (`EngineCommand::AccountReady`, qui libère l'ingestion de `wakfu.log`), puis lance l'import de
/// l'historique en ligne ([`spawn_history_import`]).
fn account_ready(uid: &str, token: &str, settings_tx: &mpsc::Sender<EngineCommand>) {
    let import = import_account_settings(token);
    let _ = settings_tx.send(EngineCommand::AccountReady(import));
    spawn_history_import(uid.to_string(), token.to_string());
}

/// **Recopie unique des réglages du compte** (2026-11-29, `docs/plan-historique-local.md` §9) :
/// roster, profil d'alertes et recherches de chat ne vivaient que sur le compte web
/// (`GET /api/v1/settings`). Tant que `local-settings.json` n'existe pas, ils sont lus une fois et
/// confiés au thread Engine, qui les enregistre ; ensuite, plus rien n'est demandé au compte.
///
/// Un 404 (route retirée du site) donne les réglages par défaut, enregistrés aussi pour ne plus
/// demander ; une autre erreur ne laisse rien derrière elle, la prochaine connexion réessaie.
fn import_account_settings(token: &str) -> AccountSettingsImport {
    if overlay_engine::local_settings::default_path().exists() {
        return AccountSettingsImport::AlreadyLocal;
    }
    match overlay_sync::fetch_account_settings_data(token) {
        Ok(data) => AccountSettingsImport::Imported {
            settings: overlay_engine::local_settings::LocalSettings::from_data(&data),
            watchlist: overlay_engine::watchlist_from_settings_json(&data),
        },
        Err(overlay_sync::SyncError::Http { status: 404, .. }) => {
            AccountSettingsImport::Unavailable
        }
        Err(err) => {
            tracing::warn!(
                "[compte] réglages du compte non recopiés ({err}) — nouvel essai à la prochaine connexion."
            );
            AccountSettingsImport::Failed
        }
    }
}

/// Un seul import à la fois : une reconnexion pendant un import en cours n'en relance pas un second.
static HISTORY_IMPORT_RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Essais par page avant d'abandonner l'import (le suivant reprendra à la prochaine connexion).
const HISTORY_IMPORT_ATTEMPTS: u32 = 3;

/// Import de l'historique en ligne (2026-11-27, `docs/plan-historique-local.md` §8) : dès que le
/// compte est connu, tout ce que le site a reçu (`GET /api/v1/history/*`) est recopié dans la base
/// locale, **une fois par compte** — l'historique doit survivre à l'arrêt du serveur. Tourne tant
/// que la connexion persistante existe (période d'import, jusqu'en janvier 2027).
///
/// 1. `set_account_uid` d'abord : les lignes déjà écrites depuis le log reçoivent leur clé du site,
///    l'import les reconnaît au lieu de les doubler (`overlay_history::account`).
/// 2. Les quatre historiques, page par page ; la base n'est ouverte que le temps d'écrire une page
///    (même règle que [`spawn_history_thread`]), et le thread Historique peut écrire entre deux.
/// 3. Import complet : noté dans la base (`mark_import_done`), jamais refait pour ce compte. Un
///    échec (réseau, serveur) n'est pas noté : la prochaine connexion recommence, sans doublon.
///
/// Thread jetable, best-effort comme ses voisins : journalisé, jamais bloquant.
fn spawn_history_import(uid: String, token: String) {
    use std::sync::atomic::Ordering;
    if HISTORY_IMPORT_RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = thread::Builder::new()
        .name("overlay-history-import".into())
        .spawn(move || {
            run_history_import(&uid, &token);
            HISTORY_IMPORT_RUNNING.store(false, Ordering::Release);
        });
    if spawned.is_err() {
        HISTORY_IMPORT_RUNNING.store(false, Ordering::Release);
    }
}

fn run_history_import(uid: &str, token: &str) {
    use overlay_history::HistoryStore;
    let path = match HistoryStore::default_path() {
        Ok(path) => path,
        Err(err) => {
            tracing::warn!(%err, "[import] historique local indisponible");
            return;
        }
    };
    let prepared = HistoryStore::open(&path).and_then(|mut store| {
        let account = store.set_account_uid(uid)?;
        Ok((account, store.import_done(uid)?))
    });
    match prepared {
        Ok((account, true)) => {
            tracing::debug!(
                cles = account.keyed,
                fondus = account.merged,
                "[import] déjà fait pour ce compte"
            );
            // Importé avant que le site ne sache le noter (2026-11-28) : le compte rendu part
            // quand même, une fois.
            report_if_needed(&path, uid, token);
            return;
        }
        Ok((account, false)) => {
            tracing::info!(
                cles = account.keyed,
                fondus = account.merged,
                "[import] historique en ligne : début"
            );
        }
        Err(err) => {
            tracing::warn!(%err, "[import] base d'historique inaccessible");
            return;
        }
    }
    match import_pages(&path, uid, token, |_| {}) {
        Ok(_) => report_if_needed(&path, uid, token),
        Err(err) => tracing::warn!("[import] interrompu — repris à la prochaine connexion : {err}"),
    }
}

/// **Import demandé par le bouton « Récupérer mon historique en ligne »**
/// (`history_recovery`, 2026-11-28) : même import que la connexion, mais refait même si ce compte
/// est déjà noté importé (rien n'est doublé), et refusé si un import automatique tourne déjà.
/// `on_page` reçoit le nombre de pages écrites.
pub(crate) fn import_history(
    uid: &str,
    token: &str,
    on_page: impl FnMut(u32),
) -> Result<overlay_history::import::PageReport, String> {
    use overlay_history::HistoryStore;
    use std::sync::atomic::Ordering;
    struct Running;
    impl Drop for Running {
        fn drop(&mut self) {
            HISTORY_IMPORT_RUNNING.store(false, Ordering::Release);
        }
    }
    if HISTORY_IMPORT_RUNNING.swap(true, Ordering::AcqRel) {
        return Err("Une récupération est déjà en cours : réessayez dans un instant.".to_string());
    }
    let _running = Running;
    let path = HistoryStore::default_path()
        .map_err(|err| format!("Historique local indisponible ({err})."))?;
    HistoryStore::open(&path)
        .and_then(|mut store| store.set_account_uid(uid))
        .map_err(|err| format!("Base d'historique inaccessible ({err})."))?;
    import_pages(&path, uid, token, on_page).map_err(|err| {
        format!("Récupération interrompue ({err}) : relancez-la, rien ne sera doublé.")
    })
}

/// Les quatre historiques, page par page (3 essais par page), puis la fin d'import notée dans la
/// base. `on_page` reçoit le nombre total de pages écrites.
fn import_pages(
    path: &std::path::Path,
    uid: &str,
    token: &str,
    mut on_page: impl FnMut(u32),
) -> Result<overlay_history::import::PageReport, String> {
    use overlay_history::{HistoryStore, ImportKind};
    let started = Instant::now();
    let fetch = |kind: ImportKind, before: Option<&str>| {
        let mut attempt = 1;
        loop {
            match overlay_sync::fetch_history_page(
                token,
                kind.path(),
                overlay_history::import::PAGE_SIZE,
                before,
            ) {
                Ok(body) => return Ok(body),
                // Un refus (jeton révoqué, route absente) ne passera pas mieux au deuxième essai.
                Err(err @ overlay_sync::SyncError::Http { status, .. })
                    if status != 429 && status < 500 =>
                {
                    return Err(err)
                }
                Err(err) if attempt >= HISTORY_IMPORT_ATTEMPTS => return Err(err),
                Err(err) => {
                    tracing::debug!(%err, attempt, "[import] page en échec, nouvel essai");
                    thread::sleep(std::time::Duration::from_secs(2 * u64::from(attempt)));
                    attempt += 1;
                }
            }
        }
    };
    let mut pages = 0u32;
    let total = overlay_history::import_all(
        || HistoryStore::open(path),
        fetch,
        |progress| {
            pages += 1;
            on_page(pages);
            tracing::debug!(
                type_ = progress.kind.label(),
                pages = progress.pages,
                ajoutes = progress.report.inserted,
                deja_la = progress.report.present,
                "[import] page écrite"
            );
        },
    )
    .map_err(|err| err.to_string())?;
    if let Err(err) =
        HistoryStore::open(path).and_then(|mut store| store.mark_import_done(uid, now_ms()))
    {
        tracing::warn!(%err, "[import] fin d'import non notée (sera refait, sans doublon)");
    }
    tracing::info!(
        ajoutes = total.inserted,
        deja_la = total.present,
        ecartes = total.skipped,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "[import] historique en ligne recopié dans la base locale"
    );
    Ok(total)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// **Dit au site que ce compte a récupéré son historique** (`POST /api/v1/history/imported`,
/// colonne `users.history_imported`, 2026-11-28) : le mainteneur sait ainsi qui prévenir avant
/// l'arrêt du serveur. Appelé seulement après un import complet sans erreur ; noté dans la base
/// locale pour ne pas le refaire à chaque connexion.
pub(crate) fn report_history_imported(uid: &str, token: &str) -> Result<(), String> {
    use overlay_history::HistoryStore;
    overlay_sync::client::mark_history_imported(token).map_err(|err| err.to_string())?;
    if let Ok(path) = HistoryStore::default_path() {
        if let Err(err) = HistoryStore::open(&path)
            .and_then(|mut store| store.mark_import_reported(uid, now_ms()))
        {
            tracing::debug!(%err, "[import] compte rendu non noté localement (sera renvoyé)");
        }
    }
    tracing::info!("[import] récupération notée par le site");
    Ok(())
}

/// [`report_history_imported`] après un import automatique, s'il n'a pas déjà été fait. Un échec
/// est seulement journalisé : la prochaine connexion réessaiera.
fn report_if_needed(path: &std::path::Path, uid: &str, token: &str) {
    let reported = overlay_history::HistoryStore::open(path)
        .and_then(|store| store.import_reported(uid))
        .unwrap_or(false);
    if reported {
        return;
    }
    if let Err(err) = report_history_imported(uid, token) {
        tracing::warn!("[import] récupération non notée par le site (réessai à la prochaine connexion) : {err}");
    }
}

// ── Mise à jour automatique (2026-09-15, docs/plan-mise-a-jour.md §7) ──────────────────────────

/// Ce que l'hôte demande au thread de mise à jour — voir [`spawn_update_thread`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateCommand {
    /// Lire le manifeste et rendre un verdict. `install_if_available` : télécharger et mettre en
    /// place aussitôt si une version plus récente existe (démarrage avec « Installer
    /// automatiquement » coché, ou « Réessayer » d'une mise à jour obligatoire) ; sinon se
    /// contenter de la signaler (bouton « Recherche de mise à jour »).
    Check { install_if_available: bool },
    /// Télécharger et mettre en place la version signalée disponible par la dernière
    /// vérification — bouton « Mettre à jour vers X » de la fenêtre Options. Sans verdict
    /// « disponible » en mémoire, revient à `Check { install_if_available: true }`.
    Download,
}

/// Deux vérifications manuelles ne se suivent pas à moins de trente secondes (anti-rafale sur le
/// bouton) ; une demande d'installation, elle, passe toujours.
const MANUAL_CHECK_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30);

/// Le thread de mise à jour — `std::thread` bloquant comme ses voisins, un seul modèle de
/// concurrence dans le binaire (§7.3 du plan d'architecture). Il ne fait que ce que
/// `overlay_sync::update` sait faire, dans l'ordre du §7 du plan de mise à jour, et publie chaque
/// pas dans `status` (réveil de l'hôte par `UserEvent::UpdateProgress`) :
///
/// 1. `Check` : `Checking` → `UpToDate` / `Available` / `Unavailable`. L'étape de démarrage est
///    résolue (`StartupProgress::mark_update_resolved`) sauf si l'installation suit.
/// 2. `Download` (ou `Check` avec installation) : `Downloading { received, total }` par bloc →
///    `Verifying` → `ReadyToInstall { staged }`. Pendant tout ce temps
///    `StartupProgress::set_update_blocking(true)` : l'écran de chargement reste, garde-fou
///    compris, et la fenêtre Options a rendu la main.
/// 3. C'est l'**hôte** qui installe (`App::install_update_if_ready`, à chaque tick) : le
///    remplacement de l'exe et la relance doivent précéder `event_loop.exit()`, que seul le thread
///    principal peut appeler. Le thread, lui, a fini son travail à `ReadyToInstall`.
///
/// Un échec publie `Failed { headline, detail, mandatory }` ; si la mise à jour n'était pas
/// obligatoire, le démarrage est débloqué et résolu (l'overlay repart avec sa version, on
/// réessaiera au prochain lancement) ; si elle l'était, l'écran reste sur « Mise à jour requise »
/// jusqu'à un `Check { install_if_available: true }` (« Réessayer »).
///
/// **Le dossier de l'exe est sondé avant tout téléchargement** (`check_writable_install_dir`,
/// §12 du plan) : un exe posé dans un dossier protégé donne un échec explicite tout de suite,
/// jamais un téléchargement de quinze mégaoctets suivi d'un « accès refusé ».
pub fn spawn_update_thread(
    status: Arc<ArcSwap<overlay_sync::update::UpdateStatus>>,
    startup: Arc<StartupProgress>,
    command_rx: mpsc::Receiver<UpdateCommand>,
    proxy: EventLoopProxy<UserEvent>,
) {
    use overlay_sync::update::{self, UpdateStatus, Verdict};

    thread::Builder::new()
        .name("overlay-update".into())
        .spawn(move || {
            let publish = |next: UpdateStatus| {
                status.store(Arc::new(next));
                let _ = proxy.send_event(UserEvent::UpdateProgress);
            };
            let resolve_startup = || {
                startup.mark_update_resolved();
                let _ = proxy.send_event(UserEvent::StartupProgress);
            };
            // Verdict « disponible » de la dernière vérification, gardé pour un `Download`.
            let mut available: Option<(update::Manifest, update::Asset, bool)> = None;
            let mut last_manual_check: Option<std::time::Instant> = None;

            while let Ok(command) = command_rx.recv() {
                if status.load().is_busy() {
                    continue; // une opération à la fois — commande ignorée
                }
                let (need_check, install) = match command {
                    UpdateCommand::Check {
                        install_if_available,
                    } => (true, install_if_available),
                    UpdateCommand::Download => (available.is_none(), true),
                };
                if need_check {
                    if !install {
                        if let Some(at) = last_manual_check {
                            if at.elapsed() < MANUAL_CHECK_COOLDOWN {
                                tracing::info!(
                                    "[mise à jour] vérification demandée trop tôt après la précédente — ignorée."
                                );
                                continue;
                            }
                        }
                        last_manual_check = Some(std::time::Instant::now());
                    }
                    publish(UpdateStatus::Checking);
                    tracing::info!(
                        "[mise à jour] lecture de {}",
                        update::manifest_url(update::MANIFEST_NAME)
                    );
                    match update::manifest::check(crate::build_info::VERSION) {
                        Ok(Verdict::UpToDate) => {
                            tracing::info!(
                                "[mise à jour] {} est la dernière version publiée.",
                                crate::build_info::VERSION
                            );
                            available = None;
                            publish(UpdateStatus::UpToDate {
                                checked_at: std::time::Instant::now(),
                            });
                            resolve_startup();
                            continue;
                        }
                        Ok(Verdict::Available {
                            manifest,
                            asset,
                            mandatory,
                        }) => {
                            tracing::info!(
                                "[mise à jour] version {} disponible ({} à télécharger{})",
                                manifest.version,
                                update::human_size(asset.size),
                                if mandatory { ", obligatoire" } else { "" }
                            );
                            publish(UpdateStatus::Available {
                                version: manifest.version.clone(),
                                download_size: asset.size,
                                mandatory,
                                notes_url: manifest.notes_url.clone(),
                                checked_at: std::time::Instant::now(),
                            });
                            available = Some((*manifest, asset, mandatory));
                            if !(install || mandatory) {
                                resolve_startup();
                                continue;
                            }
                        }
                        Err(err) => {
                            tracing::warn!(
                                "[mise à jour] vérification impossible : {err} — l'overlay continue avec sa version."
                            );
                            publish(UpdateStatus::Unavailable {
                                reason: err.to_string(),
                                checked_at: std::time::Instant::now(),
                            });
                            resolve_startup();
                            continue;
                        }
                    }
                }
                if let Some(entry) = available.clone() {
                    download_and_stage(&publish, &startup, entry);
                }
            }
        })
        .expect("échec de création du thread de mise à jour");
}

/// Téléchargement, vérification et mise en place d'une version — voir [`spawn_update_thread`].
fn download_and_stage(
    publish: &dyn Fn(overlay_sync::update::UpdateStatus),
    startup: &StartupProgress,
    (manifest, asset, mandatory): (
        overlay_sync::update::Manifest,
        overlay_sync::update::Asset,
        bool,
    ),
) {
    use overlay_sync::update::{self, UpdateStatus};

    let version = manifest.version.clone();
    let fail = |err: &update::UpdateError| {
        tracing::warn!("[mise à jour] échec vers {version} : {err}");
        publish(UpdateStatus::Failed {
            headline: update::headline(err).to_string(),
            detail: err.to_string(),
            mandatory,
        });
        // Non obligatoire : l'overlay démarre (ou continue) avec sa version. Obligatoire : l'écran
        // reste bloqué sur « Mise à jour requise » jusqu'à « Réessayer ».
        startup.set_update_blocking(mandatory);
        if !mandatory {
            startup.mark_update_resolved();
        }
    };

    startup.set_update_blocking(true);
    if let Err(reason) = update::apply::check_writable_install_dir() {
        fail(&update::UpdateError::Io(reason));
        return;
    }
    let dir = update::updates_dir();
    let dest = dir.join(&asset.name);
    let url = update::asset_url(&version, &asset.name);
    tracing::info!(
        "[mise à jour] téléchargement de {url} ({})",
        update::human_size(asset.size)
    );
    publish(UpdateStatus::Downloading {
        version: version.clone(),
        received: 0,
        total: asset.size,
    });
    // Un état publié par bloc de 64 Kio ferait redessiner la fenêtre à chaque bloc : au plus dix
    // publications par seconde, et toujours la dernière.
    let mut last_publish = std::time::Instant::now();
    let mut on_progress = |received: u64, total: u64| {
        if received == total || last_publish.elapsed() >= std::time::Duration::from_millis(100) {
            last_publish = std::time::Instant::now();
            publish(UpdateStatus::Downloading {
                version: version.clone(),
                received,
                total,
            });
        }
    };
    if let Err(err) =
        update::download::fetch_to_file(&url, &dest, asset.size, &asset.sha256, &mut on_progress)
    {
        fail(&err);
        return;
    }
    publish(UpdateStatus::Verifying {
        version: version.clone(),
    });
    match update::apply::stage(
        &dest,
        &version,
        asset.installed.size,
        &asset.installed.sha256,
        &dir,
    ) {
        Ok(staged) => {
            let _ = std::fs::remove_file(&dest);
            tracing::info!(
                "[mise à jour] {} vérifiée et prête : {}",
                version,
                staged.display()
            );
            publish(UpdateStatus::ReadyToInstall {
                version,
                staged,
                mandatory,
            });
        }
        Err(err) => fail(&err),
    }
}
