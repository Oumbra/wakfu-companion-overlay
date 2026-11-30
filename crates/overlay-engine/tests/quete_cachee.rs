//! Retour utilisateur (2026-11-30) : le Récap affichait « Quête n° 3713 … non attribuée ×1 ».
//! 3713 est un succès caché, débloqué en quittant un donjon : absent du référentiel des quêtes
//! et sans message de chat « Vous avez réussi la quête … ». Ce n'est pas une quête : aucune
//! rafale ne doit en sortir.
//!
//! Lignes reprises du `wakfu.log` fourni avec le retour (3713 à 22:13:18, Almanax 5259 à
//! 13:26:33 suivi de « Vous avez réussi la quête Inooni. »).

use overlay_engine::Engine;
use overlay_ingest::LineBatch;

/// Chemins temporaires dédiés — jamais `Engine::new()` dans un test d'intégration.
fn engine(test: &str) -> Engine {
    let store_dir = std::env::temp_dir().join(format!(
        "wakfu-overlay-engine-test-{}-{}-{}",
        module_path!().replace("::", "_"),
        test,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&store_dir);
    Engine::with_stores(
        store_dir.join("watchlist-counts.json"),
        store_dir.join("fights"),
    )
    .expect("création de l'Engine")
}

fn reussite(time: &str, id: i64) -> String {
    format!(
        " INFO {time} [AWT-EventQueue-0] (bfK:356) - ! Achievement unlocked ! : {id} on Mon Nov 30 23:13:17 CET 2026 (server time)"
    )
}

fn jeu(time: &str, message: &str) -> String {
    format!(" INFO {time} [AWT-EventQueue-0] (aOr:174) - [Information (jeu)] {message}")
}

fn rafales(engine: &mut Engine, lines: Vec<String>) -> Vec<(i64, u32)> {
    engine
        .ingest_batch(&LineBatch {
            lines,
            is_initial_load: false,
        })
        .expect("ingestion du lot");
    engine
        .drain_quest_bursts()
        .into_iter()
        .map(|b| (b.quest_id, b.count))
        .collect()
}

#[test]
fn un_succes_cache_sans_message_n_est_pas_une_quete() {
    let mut engine = engine("cache");
    let lignes = vec![
        jeu(
            "22:13:18,138",
            "Machina Destructiva est désormais à son niveau réel 219",
        ),
        reussite("22:13:18,139", 3713),
        jeu(
            "22:13:18,159",
            "Draco Flammans est désormais à son niveau réel 129",
        ),
    ];
    assert_eq!(rafales(&mut engine, lignes), vec![]);
}

#[test]
fn une_quete_du_referentiel_donne_une_rafale() {
    let mut engine = engine("connue");
    let lignes = vec![
        reussite("13:26:33,092", 5259),
        jeu("13:26:33,092", "Vous avez réussi la quête Inooni."),
        reussite("13:26:33,105", 5259),
    ];
    assert_eq!(rafales(&mut engine, lignes), vec![(5259, 2)]);
}

#[test]
fn un_id_inconnu_annonce_par_le_chat_reste_une_quete() {
    // Référentiel en retard sur le jeu : une nouvelle quête, absente de `quests.json`, garde sa
    // ligne puisque le chat la nomme.
    let mut engine = engine("annoncee");
    let lignes = vec![
        reussite("10:00:00,000", 999_999),
        jeu("10:00:00,001", "Vous avez réussi la quête Nouveauté."),
    ];
    assert_eq!(rafales(&mut engine, lignes), vec![(999_999, 1)]);
}
