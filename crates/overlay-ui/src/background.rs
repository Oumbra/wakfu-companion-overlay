//! **Threads de fond partagés par les deux binaires** (2026-09-14) : référentiel embarqué
//! (`spawn_referentiel_thread`), historique local (`spawn_history_thread`), session d'une version
//! antérieure (`spawn_legacy_session_thread`) et mise à jour (`spawn_update_thread`). Rien n'y
//! dépend de l'OS — `std::thread`, `mpsc`, `ArcSwap`, `overlay_sync` et un `EventLoopProxy`.
//!
//! **Le thread Sync a été retiré le 2026-11-29** (`docs/plan-historique-local.md` §9) : il vidait
//! la file d'envoi de l'historique vers le site et répliquait les compteurs de Suivi
//! (`PATCH /api/v1/settings`). **Le thread Auth aussi, le même jour** : l'overlay démarre sans
//! compte et ne garde plus de session. La connexion ne sert qu'au bouton « Récupérer mon
//! historique en ligne » (`history_recovery`), le temps de l'import ; une session laissée dans le
//! trousseau par une version antérieure est terminée en arrière-plan au démarrage
//! ([`spawn_legacy_session_thread`]).
//!
//! Les threads de chargement signalent au [`crate::startup::StartupProgress`] partagé la fin de
//! leur chargement initial, ce qui fait tomber l'écran de chargement de la Carte (voir
//! `panels::login`).

use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use arc_swap::ArcSwap;
use overlay_engine::{CatalogIndex, DungeonIndex};

use winit::event_loop::EventLoopProxy;

use crate::engine_thread::{AccountSettingsImport, EngineCommand};
use crate::render_content::UserEvent;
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
            // Correction du référentiel des donjons : les combats déjà en base sont reclassés dès
            // le démarrage, sans attendre le prochain combat.
            wait_for_referentiel(&catalog);
            let backfill = overlay_history::HistoryStore::open(&path).and_then(|mut store| {
                store.backfill_dungeons(overlay_history::Referentiels {
                    catalog: &catalog.load(),
                    dungeons: &dungeons.load(),
                })
            });
            match backfill {
                Ok(0) => {}
                Ok(count) => tracing::info!(combats = count, "historique : donjons reclassés"),
                Err(err) => tracing::warn!(%err, "reclassement des donjons impossible"),
            }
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

/// **Une session d'une version antérieure attend-elle dans le trousseau ?** — un jeton natif y
/// est resté (les versions d'avant le 2026-11-29 gardaient la connexion). Lu par l'hôte au
/// démarrage pour savoir si l'ingestion doit attendre la recopie des réglages du compte
/// (`engine_thread::EngineHandles::await_account_settings`).
pub fn legacy_session_pending() -> bool {
    overlay_sync::token_store::load_token().is_some()
}

/// **Termine la session d'une version antérieure** (2026-11-29, `docs/plan-historique-local.md`
/// §9.2) — thread jetable lancé au démarrage, qui ne fait rien sans jeton dans le trousseau
/// (installation neuve, ou session déjà terminée).
///
/// Avec un jeton, dans l'ordre :
///
/// 1. `GET /api/v1/auth/me` — l'identifiant du compte. Un refus (401/403 : session révoquée ou
///    expirée) efface le jeton, il n'y a plus rien à finir ; une panne le garde pour le prochain
///    lancement.
/// 2. La recopie unique des réglages du compte si `local-settings.json` n'existe pas
///    ([`import_account_settings`]), confiée au thread Engine — toujours, même en échec, pour
///    libérer l'ingestion qui l'attend.
/// 3. L'import de l'historique en ligne s'il n'est pas fait, puis `POST /api/v1/history/imported`
///    ([`run_history_import`]).
/// 4. Tout a réussi : `DELETE /api/v1/auth/native/session` et le jeton quitte le trousseau
///    ([`forget_stored_session`]). Sinon le jeton reste, et le prochain lancement reprend là où
///    celui-ci s'est arrêté (rien n'est doublé).
///
/// Rien ici ne bloque l'affichage : les fenêtres de l'overlay s'ouvrent sans attendre ce thread.
pub fn spawn_legacy_session_thread(settings_tx: mpsc::Sender<EngineCommand>) {
    let Some(token) = overlay_sync::token_store::load_token() else {
        return;
    };
    let spawned = thread::Builder::new()
        .name("overlay-legacy-session".into())
        .spawn({
            let settings_tx = settings_tx.clone();
            move || finish_legacy_session(&token, &settings_tx)
        });
    if spawned.is_err() {
        // Sans thread, l'ingestion ne doit pas attendre son échéance pour rien.
        let _ = settings_tx.send(EngineCommand::AccountSettings(
            AccountSettingsImport::Failed,
        ));
    }
}

fn finish_legacy_session(token: &str, settings_tx: &mpsc::Sender<EngineCommand>) {
    tracing::info!(
        "[compte] session d'une version antérieure trouvée — import puis fin de session."
    );
    let uid = match overlay_sync::client::fetch_account_id(token) {
        Ok(uid) => uid,
        Err(overlay_sync::SyncError::Http {
            status: 401 | 403, ..
        }) => {
            tracing::info!("[compte] session déjà révoquée ou expirée — jeton effacé.");
            overlay_sync::token_store::clear_token();
            let _ = settings_tx.send(EngineCommand::AccountSettings(
                AccountSettingsImport::Failed,
            ));
            return;
        }
        Err(err) => {
            tracing::warn!(
                "[compte] serveur injoignable ({err}) — import et fin de session au prochain lancement."
            );
            let _ = settings_tx.send(EngineCommand::AccountSettings(
                AccountSettingsImport::Failed,
            ));
            return;
        }
    };
    let import = import_account_settings(token);
    let settings_ok = import != AccountSettingsImport::Failed;
    let _ = settings_tx.send(EngineCommand::AccountSettings(import));
    let history_ok = run_history_import(&uid, token);
    if settings_ok && history_ok {
        forget_stored_session(token);
    } else {
        tracing::info!("[compte] session gardée — import repris au prochain lancement.");
    }
}

/// **Efface la session côté serveur, puis le jeton du trousseau** — la fin de toute connexion
/// depuis le 2026-11-29 : aucune session ne persiste. Le jeton n'est effacé que si le serveur a
/// répondu (session effacée, ou déjà inconnue) : hors ligne, il reste pour qu'un prochain essai
/// puisse encore nommer la session à effacer.
fn forget_stored_session(token: &str) {
    match overlay_sync::client::delete_native_session(token) {
        Ok(_) => {
            overlay_sync::token_store::clear_token();
            tracing::info!("[compte] session effacée côté serveur — jeton effacé du trousseau.");
        }
        Err(overlay_sync::SyncError::Http {
            status: 401 | 403 | 404,
            ..
        }) => {
            overlay_sync::token_store::clear_token();
            tracing::info!("[compte] session déjà inconnue du serveur — jeton effacé du trousseau.");
        }
        Err(err) => tracing::warn!(
            "[compte] session non effacée côté serveur ({err}) — nouvel essai au prochain lancement."
        ),
    }
}

/// [`forget_stored_session`] pour le jeton du trousseau, s'il y en a un — appelé par
/// `history_recovery` à la fin d'une récupération : une session d'une version antérieure n'a plus
/// de raison d'être une fois l'historique recopié.
pub(crate) fn forget_stored_session_if_any() {
    if let Some(token) = overlay_sync::token_store::load_token() {
        forget_stored_session(&token);
    }
}

/// **Recopie unique des réglages du compte** (2026-11-29, `docs/plan-historique-local.md` §9) :
/// roster, profil d'alertes et recherches de chat ne vivaient que sur le compte web
/// (`GET /api/v1/settings`). Tant que `local-settings.json` n'existe pas, ils sont lus une fois et
/// confiés au thread Engine, qui les enregistre ; ensuite, plus rien n'est demandé au compte.
///
/// Un 404 (route retirée du site) donne les réglages par défaut, enregistrés aussi pour ne plus
/// demander ; une autre erreur ne laisse rien derrière elle, la prochaine connexion réessaie.
pub(crate) fn import_account_settings(token: &str) -> AccountSettingsImport {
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

/// Un seul import à la fois : le bouton de récupération est refusé pendant un import de fin de
/// session, et inversement.
static HISTORY_IMPORT_RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Essais par page avant d'abandonner l'import (le suivant reprendra au prochain lancement).
const HISTORY_IMPORT_ATTEMPTS: u32 = 3;

/// Import de l'historique en ligne pour une session d'une version antérieure (2026-11-27,
/// `docs/plan-historique-local.md` §8) : tout ce que le site a reçu (`GET /api/v1/history/*`) est
/// recopié dans la base locale, **une fois par compte** — l'historique doit survivre à l'arrêt du
/// serveur. Rend `true` quand l'import est complet ET noté par le site : la session peut alors
/// être effacée.
///
/// 1. `set_account_uid` d'abord : les lignes déjà écrites depuis le log reçoivent leur clé du site,
///    l'import les reconnaît au lieu de les doubler (`overlay_history::account`).
/// 2. Les quatre historiques, page par page ; la base n'est ouverte que le temps d'écrire une page
///    (même règle que [`spawn_history_thread`]), et le thread Historique peut écrire entre deux.
/// 3. Import complet : noté dans la base (`mark_import_done`), jamais refait pour ce compte. Un
///    échec (réseau, serveur) n'est pas noté : le prochain lancement recommence, sans doublon.
///
/// Best-effort comme ses voisins : journalisé, jamais bloquant.
fn run_history_import(uid: &str, token: &str) -> bool {
    use std::sync::atomic::Ordering;
    if HISTORY_IMPORT_RUNNING.swap(true, Ordering::AcqRel) {
        tracing::info!(
            "[import] récupération déjà en cours — fin de session au prochain lancement."
        );
        return false;
    }
    let done = run_history_import_inner(uid, token);
    HISTORY_IMPORT_RUNNING.store(false, Ordering::Release);
    done
}

fn run_history_import_inner(uid: &str, token: &str) -> bool {
    use overlay_history::HistoryStore;
    let path = match HistoryStore::default_path() {
        Ok(path) => path,
        Err(err) => {
            tracing::warn!(%err, "[import] historique local indisponible");
            return false;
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
            return report_if_needed(&path, uid, token);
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
            return false;
        }
    }
    match import_pages(&path, uid, token, |_| {}) {
        Ok(_) => report_if_needed(&path, uid, token),
        Err(err) => {
            tracing::warn!("[import] interrompu — repris au prochain lancement : {err}");
            false
        }
    }
}

/// **Import demandé par le bouton « Récupérer mon historique en ligne »**
/// (`history_recovery`, 2026-11-28) : même import que la fin de session, mais refait même si ce
/// compte est déjà noté importé (rien n'est doublé), et refusé si un autre import tourne déjà.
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
/// locale pour ne pas le refaire.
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

/// [`report_history_imported`] après un import de fin de session, s'il n'a pas déjà été fait. Rend
/// `true` si le site sait (déjà, ou à l'instant) ; un échec est journalisé et le prochain
/// lancement réessaiera.
fn report_if_needed(path: &std::path::Path, uid: &str, token: &str) -> bool {
    let reported = overlay_history::HistoryStore::open(path)
        .and_then(|store| store.import_reported(uid))
        .unwrap_or(false);
    if reported {
        return true;
    }
    match report_history_imported(uid, token) {
        Ok(()) => true,
        Err(err) => {
            tracing::warn!("[import] récupération non notée par le site (réessai au prochain lancement) : {err}");
            false
        }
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
