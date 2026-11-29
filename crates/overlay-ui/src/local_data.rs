//! **Effacement des données locales** — le droit à l'effacement (RGPD art. 17) rendu exerçable
//! depuis l'overlay, constat **C5** de [`docs/analyse-rgpd.md`](../../../docs/analyse-rgpd.md).
//!
//! Un seul geste depuis le 2026-11-29 : le bouton « Supprimer les données locales » (fenêtre
//! Options › À propos › Vos données). Il emporte la racine de dossiers en entier (et l'ancienne, si
//! elle subsiste), les jetons du trousseau système (tous les déploiements,
//! `token_store::clear_all_tokens`), l'inscription au démarrage de l'ordinateur et les clés de
//! registre de l'overlay (Windows) — l'état d'une installation neuve. La portée « déconnexion »
//! a disparu avec la connexion persistante (`docs/plan-historique-local.md` §9).
//!
//! Le geste commence par **effacer la session côté serveur** ([`revoke_server_session`]), s'il en
//! reste une dans le trousseau (une version antérieure qui gardait la connexion) : un jeton effacé
//! du disque restait valide en base. C'est la seule partie de l'effacement qui ne dépend pas de
//! cette machine, et la seule qui puisse échouer sans conséquence : hors ligne, la purge locale se
//! fait quand même et la session expire d'elle-même côté serveur.
//!
//! L'historique local (`history.sqlite3`, 2026-11-27) part avec le reste. Le thread qui l'écrit ne
//! garde la base ouverte que le temps d'un lot (`background::spawn_history_thread`), pour que cet
//! effacement puisse la supprimer sous Windows.
//!
//! L'ancienne file d'envoi (`sync-queue.sqlite3`, retirée le 2026-11-29) est supprimée au
//! démarrage avec les autres fichiers devenus inutiles ([`remove_obsolete_caches`]).
//!
//! ## Une racine, plus l'ancienne tant qu'elle existe
//!
//! Depuis le 2026-09-19 tout le dépôt construit ses dossiers par `overlay_engine::app_dirs`
//! (constat C13) : une seule racine, `wakfu-companion-overlay`. L'ancienne racine de `config.toml`
//! et des gabarits (`%APPDATA%\Oumbra\wakfu-companion-overlay\` sous Windows) est migrée puis
//! supprimée au démarrage (`config::migrate_legacy_root`) ; l'effacement la liste quand même, au
//! cas où elle aurait survécu à une migration en échec — un effacement complet ne doit rien
//! laisser derrière lui. Sous Linux les deux se confondent : les chemins sont **dédupliqués**
//! ([`targets`]).
//!
//! ## Ce que « best-effort » veut dire ici
//!
//! Aucune suppression n'est vitale et aucune n'interrompt quoi que ce soit : un fichier absent est
//! le résultat attendu, un fichier verrouillé (antivirus, journal du jour ouvert par un autre
//! process) est journalisé dans le [`PurgeReport`] et la purge continue. Le rapport est rendu à
//! l'appelant, qui le journalise.
//!
//! **L'appelant doit garantir que rien ne réécrit derrière.** Les threads qui écrivent ces
//! fichiers tiennent leur contenu en mémoire : une purge seule serait défaite par la prochaine
//! sauvegarde périodique. C'est pourquoi le récap de l'hôte est purgé d'abord
//! (`recap_session::RecapSession::purge`), et pourquoi le bouton **ferme l'overlay** juste après.

use std::path::{Path, PathBuf};

/// Nom de projet de la racine « sans qualifieur » — celle de `logging::log_dir`,
/// `overlay_engine::fight_store`/`watchlist`/`local_settings` et de tout `overlay_sync` (jeton,
/// icônes, mises à jour). Les crates concernés ont chacun la même constante, avec la même variante
/// de test : un test qui purge ne doit jamais viser le vrai dossier de l'utilisateur.
#[cfg(not(test))]
const SHARED_APP_NAME: &str = "wakfu-companion-overlay";
#[cfg(test)]
const SHARED_APP_NAME: &str = "wakfu-companion-overlay-test";

/// Ce qu'une purge a fait — rendu à l'appelant plutôt que journalisé ici : c'est lui qui sait
/// depuis quel geste elle part, et le journal fait partie de ce qui est effacé.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PurgeReport {
    /// Chemins effectivement supprimés.
    pub removed: Vec<PathBuf>,
    /// Fichiers vidés sur place plutôt que supprimés — les journaux, voir la doc de module.
    pub truncated: Vec<PathBuf>,
    /// Chemins déjà absents — le cas le plus courant, et un succès.
    pub absent: usize,
    /// Chemins que le système a refusé de supprimer, avec la cause.
    pub failed: Vec<(PathBuf, String)>,
}

impl PurgeReport {
    /// Une ligne pour le journal : ce qui est parti, ce qui a résisté.
    pub fn summary(&self) -> String {
        let mut line = format!(
            "{} chemin(s) supprimé(s), {} journal(aux) vidé(s), {} déjà absent(s)",
            self.removed.len(),
            self.truncated.len(),
            self.absent
        );
        if !self.failed.is_empty() {
            line.push_str(&format!(", {} en échec", self.failed.len()));
        }
        line
    }
}

/// La racine de données et de configuration de l'overlay — la même que `crate::config`, avec le
/// nom de projet de CE crate (suffixe `-test` sous `cfg(test)`).
fn shared_dirs() -> Option<directories::ProjectDirs> {
    overlay_engine::app_dirs::project_dirs(SHARED_APP_NAME)
}

/// **Les chemins que l'effacement emporte**, dans l'ordre de suppression et sans doublon.
pub fn targets() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    {
        {
            // La racine en entier — voir « Une racine, plus l'ancienne » dans la doc de module.
            // Rien n'est énuméré fichier par fichier ici : un cache ajouté demain dans cette
            // racine doit partir avec le reste sans que ce module l'apprenne.
            if let Some(dirs) = shared_dirs() {
                paths.push(dirs.data_dir().to_path_buf());
                paths.push(dirs.config_dir().to_path_buf());
            }
            // Sous Windows, leur parent commun (`%APPDATA%\wakfu-companion-overlay`) : il restait
            // vide derrière l'effacement (2026-09-25). `dedup` retire alors `data` et `config`,
            // contenus dedans.
            paths.extend(crate::config::own_root());
            // L'ancienne racine de `config.toml` et des gabarits, si la migration du démarrage
            // l'a laissée (échec, ou fichier apparu depuis) : son dossier propre, jamais un
            // dossier partagé avec autre chose. En chemin absolu — voir
            // `overlay_engine::app_dirs::own_root`, qui explique pourquoi pas `project_path()`.
            paths.extend(crate::config::legacy_root());
        }
    }
    dedup(paths)
}

/// Retire les doublons **et les chemins contenus dans un autre** de la liste : sous Linux les deux
/// racines se confondent, et `logs/` est sous la racine que l'effacement emporte déjà.
/// Supprimer un dossier deux fois n'est pas faux (le second passage compte un absent), mais le
/// rapport serait trompeur.
fn dedup(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut kept: Vec<PathBuf> = Vec::with_capacity(paths.len());
    for path in paths {
        if kept.iter().any(|k| path == *k || path.starts_with(k)) {
            continue;
        }
        kept.retain(|k| !k.starts_with(&path));
        kept.push(path);
    }
    kept
}

/// **Efface les données locales** et rend le rapport. Efface aussi ce qui ne vit pas dans ces
/// dossiers : les jetons du trousseau système, un par déploiement
/// (`overlay_sync::token_store::clear_all_tokens`), l'inscription au démarrage de l'ordinateur (`crate::autostart` —
/// `HKCU\…\Run` ou un `.desktop`) et, sous Windows, les deux clés de registre de l'identité de
/// notification et du protocole d'activation (`turn_watch::notify::unregister_identity`).
///
/// **Ne ferme pas l'overlay** : c'est à l'appelant, et c'est indispensable (voir la doc de
/// module).
pub fn purge() -> PurgeReport {
    // Le jeton d'abord : le seul élément effacé qui ne soit pas un fichier à nous. TOUS les
    // déploiements (2026-09-21) : le trousseau garde un jeton par déploiement depuis
    // `token_store::slot`, et « installation neuve » veut dire aucun d'eux.
    overlay_sync::token_store::clear_all_tokens();
    crate::autostart::apply(false);
    #[cfg(windows)]
    crate::turn_watch::notify::unregister_identity();
    let report = purge_paths(&targets());
    tracing::info!(
        "[données locales] effacement complet : {}.",
        report.summary()
    );
    for (path, err) in &report.failed {
        tracing::warn!("[données locales] {} non supprimé : {err}", path.display());
    }
    report
}

/// **Le geste complet du bouton « Supprimer les données locales »**, pour les deux hôtes — qui
/// enchaînent ensuite `logging::log_session_end` et la sortie de leur boucle d'événements.
///
/// Le récap de session part **avant** le reste, et pas seulement parce qu'il est dans les dossiers
/// effacés : son `Drop` réécrit `recap-session.json` quand il a des compteurs non pliés
/// (`RecapSession::save`, qui recrée son dossier parent au passage). Purgé sans ce préalable, le
/// fichier reviendrait quelques millisecondes après la purge, à la chute de l'hôte.
///
/// Ce qu'un thread de fond pourrait encore recréer entre cet appel et la fin du process (une icône
/// mise en cache, un événement remis en file) est le prix de ne pas arrêter chaque thread d'abord :
/// des dossiers presque vides, sans rien qui nomme personne. La fermeture immédiate est ce qui
/// borne cette fenêtre — voir la doc de module.
pub fn purge_everything_before_shutdown(
    recap: &mut crate::recap_session::RecapSession,
    engine_totals: &overlay_engine::SessionTotals,
) -> PurgeReport {
    revoke_server_session_within(SHUTDOWN_REVOKE_BUDGET);
    recap.purge(engine_totals, std::time::SystemTime::now());
    purge()
}

/// Ce qu'on accorde à la révocation serveur quand l'overlay est en train de se fermer — voir
/// [`revoke_server_session_within`]. Le client HTTP, lui, tolère dix secondes
/// (`overlay_sync::client`) : c'est bon pour un thread de fond, pas pour une fenêtre que
/// l'utilisateur vient de condamner et qui resterait figée d'autant.
const SHUTDOWN_REVOKE_BUDGET: std::time::Duration = std::time::Duration::from_secs(3);

/// **Efface la session côté serveur** (`client::delete_native_session`) — le jeton cesse d'être
/// utilisable pour qui en aurait pris copie, ce que l'effacement local ne pouvait pas obtenir
/// (constat C5 de `docs/analyse-rgpd.md` §3.5, route ajoutée côté `wakfu-companion` le
/// 2026-09-18).
///
/// **Bloquante** : appelée sur un thread à part par [`purge_everything_before_shutdown`], avant
/// `token_store::clear_all_tokens` — sans le jeton, plus rien ne désigne la session à effacer.
///
/// Best-effort de bout en bout : sans jeton (cas normal depuis le 2026-11-29, où aucune session
/// ne persiste) il n'y a rien à révoquer,
/// et un échec réseau est journalisé sans rien interrompre. Un effacement local doit aboutir hors
/// ligne ; la session, elle, finira par expirer côté serveur.
fn revoke_server_session() {
    let Some(token) = overlay_sync::token_store::load_token() else {
        return;
    };
    match overlay_sync::client::delete_native_session(&token) {
        Ok(true) => tracing::info!("[compte] session effacée côté serveur."),
        Ok(false) => {
            tracing::info!("[compte] aucune session à effacer côté serveur (déjà faite).")
        }
        Err(err) => tracing::warn!(
            "[compte] session non effacée côté serveur ({err}) — le jeton local part quand même."
        ),
    }
}

/// [`revoke_server_session`] avec un budget de temps — pour le chemin où l'overlay **se ferme**
/// derrière (le bouton « Supprimer les données locales »).
///
/// Un thread porte l'appel, et l'attente est bornée : passé le budget, on cesse d'attendre et
/// l'effacement local continue. La requête, elle, n'est pas annulée — elle part et vit sa vie le
/// peu de temps qu'il reste au processus, ce qui est mieux que rien et ne coûte rien à personne.
/// Le thread n'est pas joint (il détient son propre agent HTTP et ne touche à aucun état partagé).
fn revoke_server_session_within(budget: std::time::Duration) {
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    if std::thread::Builder::new()
        .name("overlay-revoke".into())
        .spawn(move || {
            revoke_server_session();
            let _ = done_tx.send(());
        })
        .is_err()
    {
        // Pas de thread disponible : tenter l'appel ici plutôt que de renoncer. L'interface est
        // déjà condamnée, elle peut bien attendre le temps du client HTTP.
        revoke_server_session();
        return;
    }
    if done_rx.recv_timeout(budget).is_err() {
        tracing::warn!(
            "[compte] effacement de la session côté serveur toujours en cours après {} s — \
             l'effacement local continue sans l'attendre.",
            budget.as_secs()
        );
    }
}

/// Les fichiers devenus inutiles :
///
/// - les caches du référentiel que l'overlay téléchargeait de l'API du site jusqu'au 2026-11-27
///   (catalogue, donjons, familles de monstres, serveurs de jeu) : le référentiel est désormais
///   embarqué (`overlay_engine::referentiel`) ;
/// - la file d'envoi de l'historique vers le site (`sync-queue.sqlite3` et ses fichiers de
///   journalisation SQLite), retirée le 2026-11-29 : l'historique est local (`history.sqlite3`).
///   Ce qu'elle retenait encore (événements pas encore envoyés) est déjà dans l'historique local,
///   écrit par le thread Historique depuis le 2026-11-27.
const OBSOLETE_CACHES: [&str; 7] = [
    "catalog-cache.json",
    "dungeons-cache.json",
    "monster-families-cache.json",
    "game-servers-cache.json",
    "sync-queue.sqlite3",
    "sync-queue.sqlite3-wal",
    "sync-queue.sqlite3-shm",
];

/// **Supprime les fichiers devenus inutiles** ([`OBSOLETE_CACHES`]) d'une installation antérieure.
/// Appelé à chaque démarrage par le thread Référentiel : sur une installation déjà nettoyée, ce
/// ne sont que quelques fichiers absents. Best-effort, comme le
/// reste de ce module : un échec est journalisé, rien d'autre.
pub fn remove_obsolete_caches() {
    let Some(dirs) = shared_dirs() else {
        return;
    };
    let paths: Vec<PathBuf> = OBSOLETE_CACHES
        .iter()
        .map(|name| dirs.data_dir().join(name))
        .collect();
    let report = purge_paths(&paths);
    if !report.removed.is_empty() || !report.failed.is_empty() {
        tracing::info!(rapport = %report.summary(), "anciens fichiers inutiles supprimés");
    }
}

/// Supprime chaque chemin de `paths` — fichier ou dossier entier —, sans jamais s'arrêter au
/// premier échec. Séparé de [`purge`] pour être testable sur un dossier temporaire : appelé avec
/// [`targets`], il viserait les données réelles de la machine.
fn purge_paths(paths: &[PathBuf]) -> PurgeReport {
    let mut report = PurgeReport::default();
    for path in paths {
        match remove(path) {
            Ok(true) => report.removed.push(path.clone()),
            Ok(false) => report.absent += 1,
            Err(err) => report.failed.push((path.clone(), err.to_string())),
        }
    }
    report
}

/// `Ok(true)` supprimé, `Ok(false)` déjà absent, `Err` refusé par le système.
fn remove(path: &Path) -> std::io::Result<bool> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    if metadata.is_dir() {
        std::fs::remove_dir_all(path)?;
    } else {
        std::fs::remove_file(path)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(nom: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("overlay-local-data-{nom}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn purge_efface_fichiers_et_dossiers_et_compte_les_absents() {
        let racine = tmp_dir("purge");
        let fichier = racine.join("fight-1.json");
        std::fs::write(&fichier, "{}").unwrap();
        let dossier = racine.join("turn-templates");
        std::fs::create_dir_all(dossier.join("sous-dossier")).unwrap();
        std::fs::write(dossier.join("Heros.png"), "png").unwrap();
        let absent = racine.join("jamais-ecrit.json");

        let rapport = purge_paths(&[fichier.clone(), dossier.clone(), absent]);

        assert!(!fichier.exists(), "le fichier devait partir");
        assert!(!dossier.exists(), "le dossier devait partir en entier");
        assert_eq!(rapport.removed.len(), 2);
        assert_eq!(rapport.absent, 1);
        assert!(rapport.failed.is_empty(), "{:?}", rapport.failed);
        assert!(rapport.summary().contains("2 chemin(s) supprimé(s)"));

        let _ = std::fs::remove_dir_all(racine);
    }

    /// Le cas Linux de la doc de module : les deux racines `ProjectDirs` se confondent, et `logs/`
    /// est sous la racine que l'effacement complet emporte déjà. Un doublon dans la liste ne
    /// casserait rien, mais le rapport compterait des absents inventés.
    #[test]
    fn les_chemins_contenus_dans_un_autre_sont_retires() {
        let racine = PathBuf::from("/tmp/overlay-dedup");
        let liste = dedup(vec![
            racine.join("logs"),
            racine.clone(),
            racine.clone(),
            racine.join("data/fight-1.json"),
            PathBuf::from("/tmp/overlay-dedup-bis"),
        ]);
        assert_eq!(
            liste,
            vec![racine, PathBuf::from("/tmp/overlay-dedup-bis")],
            "la racine doit absorber ses descendants, et un voisin de même préfixe rester"
        );
    }

    /// L'effacement ne rend jamais une liste vide sur une machine où `ProjectDirs` répond (sinon
    /// le bouton ne ferait rien du tout), et il emporte `config.toml`.
    ///
    /// **Ce test LIT des chemins, il n'efface rien** — et aucun test de ce module n'appelle
    /// [`purge`] : il viserait les données réelles de la machine qui lance la suite. Les variantes
    /// `#[cfg(test)]` des noms de projet ne protègent que le crate en cours de test
    /// (`crate::config` ici), pas celles d'`overlay-engine` ni d'`overlay-sync`, qui sont alors
    /// compilés en mode normal. Seul [`purge_paths`], qui prend ses chemins en argument, se teste
    /// sur un dossier temporaire.
    #[test]
    fn l_effacement_vise_la_configuration() {
        let tout = targets();
        assert!(!tout.is_empty(), "effacement vide");
        let config = crate::config::project_dirs()
            .map(|dirs| dirs.config_dir().join("config.toml"))
            .expect("racine de configuration");
        assert!(
            tout.iter().any(|p| config.starts_with(p)),
            "l'effacement complet doit emporter config.toml"
        );
    }

    /// Les anciens caches partent, un fichier voisin reste.
    #[test]
    fn les_caches_obsoletes_sont_supprimes_et_rien_d_autre() {
        let data = shared_dirs().unwrap().data_dir().to_path_buf();
        std::fs::create_dir_all(&data).unwrap();
        for name in OBSOLETE_CACHES {
            std::fs::write(data.join(name), "{}").unwrap();
        }
        let voisin = data.join("icons");
        std::fs::create_dir_all(&voisin).unwrap();

        remove_obsolete_caches();

        for name in OBSOLETE_CACHES {
            assert!(!data.join(name).exists(), "{name} devait partir");
        }
        assert!(voisin.exists(), "le cache d'icônes doit rester");
        // Deuxième passage : rien à faire, aucune erreur.
        remove_obsolete_caches();
    }
}
