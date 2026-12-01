//! Retour utilisateur (2026-12-01) : deux instances du jeu, chacune dans son combat, rendent la
//! même quête. La fin d'UN combat validait la quête pour les personnages des DEUX instances, et
//! la question d'attribution proposait des personnages absents de ce combat.
//!
//! Les deux instances écrivent dans le même `wakfu.log`. Le jeu écrit une ligne
//! `! Achievement unlocked !` par personnage, sans nom, quelques millisecondes AVANT le
//! `[FIGHT] End fight with id N` du combat concerné : la rafale appartient au combat dont la fin
//! la suit de près, et ses candidats sont les personnages de CE combat.

use overlay_engine::{Engine, QuestBurst, RosterIndex};
use overlay_ingest::LineBatch;

const QUETE: i64 = 5259;
const COMBAT_A: i64 = 1552060583;
const COMBAT_B: i64 = 1552060999;

/// Chemins temporaires dédiés — jamais `Engine::new()` dans un test d'intégration.
fn engine(test: &str) -> Engine {
    let store_dir = std::env::temp_dir().join(format!(
        "wakfu-overlay-engine-test-{}-{}-{}",
        module_path!().replace("::", "_"),
        test,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&store_dir);
    let mut engine = Engine::with_stores(
        store_dir.join("watchlist-counts.json"),
        store_dir.join("fights"),
    )
    .expect("création de l'Engine");
    // Deux comptes : l'instance A joue Zoroark et Draco, l'instance B Machina et Lumen.
    // « Absent » n'est jamais connecté.
    engine.set_roster(Some(RosterIndex::from_settings_json(&serde_json::json!({
        "roster": [
            {
                "id": "acc-1",
                "label": "Principal",
                "isDefault": true,
                "characters": [
                    { "name": "Zoroark Shiny", "className": "sram", "gender": "m" },
                    { "name": "Draco Flammans", "className": "iop", "gender": "m" },
                    { "name": "Absent", "className": "eni", "gender": "f" },
                ],
            },
            {
                "id": "acc-2",
                "label": "Secondaire",
                "characters": [
                    { "name": "Machina Destructiva", "className": "steamer", "gender": "m" },
                    { "name": "Lumen", "className": "feca", "gender": "f" },
                ],
            },
        ],
    }))));
    engine
}

fn creation(time: &str) -> String {
    format!(" INFO {time} [AWT-EventQueue-0] (aXI:47) - CREATION DU COMBAT")
}

fn rejoint(time: &str, combat: i64, nom: &str, id: i64) -> String {
    format!(
        " INFO {time} [AWT-EventQueue-0] (faw:1405) - [_FL_] fightId={combat} {nom} breed : 1 [{id}] isControlledByAI=false obstacleId : -1 join the fight at {{Point3 : (0, 0, 0)}}"
    )
}

fn reussite(time: &str) -> String {
    format!(
        " INFO {time} [AWT-EventQueue-0] (bfK:356) - ! Achievement unlocked ! : {QUETE} on Tue Dec 01 22:45:02 CET 2026 (server time)"
    )
}

fn fin(time: &str, combat: i64) -> String {
    format!(" INFO {time} [AWT-EventQueue-0] (aWF:91) - [FIGHT] End fight with id {combat}")
}

fn jeu(time: &str, message: &str) -> String {
    format!(" INFO {time} [AWT-EventQueue-0] (aOr:174) - [Information (jeu)] {message}")
}

/// Les deux combats en cours, entrelacés comme dans le log partagé.
fn deux_combats() -> Vec<String> {
    vec![
        creation("22:40:00,000"),
        rejoint("22:40:00,010", COMBAT_A, "Zoroark Shiny", 11039360),
        rejoint("22:40:00,020", COMBAT_A, "Draco Flammans", 11649756),
        creation("22:40:01,000"),
        rejoint("22:40:01,010", COMBAT_B, "Machina Destructiva", 11243175),
        rejoint("22:40:01,020", COMBAT_B, "Lumen", 11243176),
    ]
}

fn lot(engine: &mut Engine, lines: Vec<String>) -> Vec<QuestBurst> {
    engine
        .ingest_batch(&LineBatch {
            lines,
            is_initial_load: false,
        })
        .expect("ingestion du lot");
    engine.drain_quest_bursts()
}

/// `(combat, nombre, personnages)` de chaque rafale.
fn resume(bursts: &[QuestBurst]) -> Vec<(Option<i64>, u32, Vec<String>)> {
    bursts
        .iter()
        .map(|b| {
            assert_eq!(b.quest_id, QUETE);
            (b.fight, b.count, b.played.clone())
        })
        .collect()
}

fn noms(noms: &[&str]) -> Vec<String> {
    noms.iter().map(|n| n.to_string()).collect()
}

#[test]
fn chaque_fin_de_combat_ne_valide_que_son_equipe() {
    let mut engine = engine("entrelaces");
    let mut lignes = deux_combats();
    lignes.extend([
        reussite("22:45:02,017"),
        reussite("22:45:02,020"),
        fin("22:45:02,030", COMBAT_A),
        jeu("22:45:30,000", "Machina Destructiva lance le sort Rouage"),
        reussite("22:46:10,100"),
        reussite("22:46:10,104"),
        fin("22:46:10,113", COMBAT_B),
    ]);
    assert_eq!(
        resume(&lot(&mut engine, lignes)),
        vec![
            (
                Some(COMBAT_A),
                2,
                noms(&["Zoroark Shiny", "Draco Flammans"])
            ),
            (Some(COMBAT_B), 2, noms(&["Machina Destructiva", "Lumen"])),
        ]
    );
}

#[test]
fn la_fin_du_combat_peut_arriver_au_lot_suivant() {
    let mut engine = engine("report");
    let mut lignes = deux_combats();
    lignes.extend([reussite("22:45:02,017"), reussite("22:45:02,020")]);
    // Le lot se termine avant le `End fight` : la rafale attend.
    assert!(lot(&mut engine, lignes).is_empty());
    assert_eq!(
        resume(&lot(&mut engine, vec![fin("22:45:02,030", COMBAT_A)])),
        vec![(
            Some(COMBAT_A),
            2,
            noms(&["Zoroark Shiny", "Draco Flammans"])
        )]
    );
}

#[test]
fn une_reussite_sans_fin_de_combat_est_hors_combat() {
    let mut engine = engine("pnj");
    let mut lignes = deux_combats();
    lignes.extend([
        reussite("22:45:02,017"),
        jeu("22:45:02,018", "Vous avez réussi la quête Inooni."),
        // Aucune fin de combat dans la seconde : PNJ.
        jeu("22:45:06,000", "Zoroark Shiny lance le sort Fourberie"),
    ]);
    assert_eq!(
        resume(&lot(&mut engine, lignes)),
        vec![(None, 1, Vec::new())]
    );
}

#[test]
fn une_rafale_commune_est_partagee_entre_les_deux_combats() {
    let mut engine = engine("partage");
    let mut lignes = deux_combats();
    lignes.extend([
        reussite("22:45:02,010"),
        reussite("22:45:02,012"),
        reussite("22:45:02,014"),
        reussite("22:45:02,016"),
        fin("22:45:02,030", COMBAT_A),
        fin("22:45:02,040", COMBAT_B),
    ]);
    assert_eq!(
        resume(&lot(&mut engine, lignes)),
        vec![
            (
                Some(COMBAT_A),
                2,
                noms(&["Zoroark Shiny", "Draco Flammans"])
            ),
            (Some(COMBAT_B), 2, noms(&["Machina Destructiva", "Lumen"])),
        ]
    );
}

/// Cas réel du 2026-12-01 (combat 1632070267, quête 3874) : un seul personnage avait encore la
/// quête, et le `End fight` est arrivé 1 367 ms après la réussite. La rafale doit rester celle du
/// combat, pas devenir une réussite « hors combat » proposée aux autres personnages connectés.
#[test]
fn une_fin_de_combat_tardive_garde_la_rafale_du_combat() {
    let mut engine = engine("tardive");
    let mut lignes = deux_combats();
    lignes.extend([
        reussite("22:45:02,292"),
        jeu(
            "22:45:02,292",
            "Vous avez réussi la quête Récupération de larmes.",
        ),
        fin("22:45:03,659", COMBAT_A),
    ]);
    assert_eq!(
        resume(&lot(&mut engine, lignes)),
        vec![(
            Some(COMBAT_A),
            1,
            noms(&["Zoroark Shiny", "Draco Flammans"])
        )]
    );
}
