//! Retour utilisateur (2026-12-01) : combat contre El Pochito (30 nov., 22:05:54) marqué
//! « Victoire » alors que les trois personnages étaient KO. Le log n'écrit aucun drapeau de
//! défaite dans ce cas : seule la fin `[FIGHT] End fight` suit le dernier « est KO ! ». Le parseur
//! conclut donc à la défaite quand TOUS les joueurs du combat sont KO à la fin.
//!
//! Lignes reprises du `wakfu.log` fourni avec le retour (combat 1632065798), élaguées.

use overlay_engine::{Engine, FightResult};
use overlay_ingest::LineBatch;

const COMBAT: i64 = 1632065798;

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

fn rejoint(time: &str, nom: &str, id: i64, ia: bool) -> String {
    format!(
        " INFO {time} [AWT-EventQueue-0] (faw:1405) - [_FL_] fightId={COMBAT} {nom} breed : 1 [{id}] isControlledByAI={ia} obstacleId : -1 join the fight at {{Point3 : (0, 0, 0)}}"
    )
}

fn combat(time: &str, message: &str) -> String {
    format!(" INFO {time} [AWT-EventQueue-0] (aPV:174) - [Information (combat)] {message}")
}

fn debut() -> Vec<String> {
    vec![
        " INFO 22:05:54,000 [AWT-EventQueue-0] (aXI:47) - CREATION DU COMBAT".to_string(),
        rejoint("22:05:54,010", "El Pochito", -1706442036000001, true),
        rejoint("22:05:54,020", "Zoroark Shiny", 11039360, false),
        rejoint("22:05:54,030", "Draco Flammans", 11649756, false),
        rejoint("22:05:54,040", "Machina Destructiva", 11243175, false),
        combat("22:06:00,000", "Zoroark Shiny lance le sort Fourberie"),
        combat("22:06:00,500", "El Pochito: -1 000 PV (Feu)"),
        combat("22:06:07,927", "Draco Flammans est KO !"),
        combat("22:06:10,437", "Machina Destructiva est KO !"),
    ]
}

fn fin() -> String {
    format!(" INFO 22:08:42,349 [AWT-EventQueue-0] (aWF:91) - [FIGHT] End fight with id {COMBAT}")
}

fn resultat(lignes: Vec<String>, test: &str) -> Option<FightResult> {
    let mut engine = engine(test);
    engine
        .ingest_batch(&LineBatch {
            lines: lignes,
            is_initial_load: false,
        })
        .expect("ingestion du lot");
    engine
        .snapshot()
        .fights
        .into_iter()
        .find(|f| f.fight_id == COMBAT)
        .expect("combat présent")
        .result
}

#[test]
fn tous_les_joueurs_ko_donne_une_defaite() {
    let mut lignes = debut();
    lignes.push(combat("22:08:42,024", "Zoroark Shiny est KO !"));
    lignes.push(fin());
    assert_eq!(resultat(lignes, "tous-ko"), Some(FightResult::Lost));
}

#[test]
fn un_joueur_debout_donne_une_victoire() {
    let mut lignes = debut();
    lignes.push(combat("22:08:40,000", "El Pochito est KO !"));
    lignes.push(fin());
    assert_eq!(resultat(lignes, "un-debout"), Some(FightResult::Won));
}

#[test]
fn un_joueur_releve_qui_rejoue_n_est_plus_ko() {
    let mut lignes = debut();
    lignes.push(combat("22:08:00,000", "Zoroark Shiny est KO !"));
    lignes.push(combat(
        "22:08:10,000",
        "Draco Flammans lance le sort Flamiche",
    ));
    lignes.push(combat("22:08:40,000", "El Pochito est KO !"));
    lignes.push(fin());
    assert_eq!(resultat(lignes, "releve"), Some(FightResult::Won));
}
