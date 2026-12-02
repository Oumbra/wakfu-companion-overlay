//! Sortie figée du parseur natif : nombre d'entrées et empreinte de leur `Debug`, par log de test
//! et par taille de lot (le `flush` de fin de lot compte, d'où plusieurs tailles).
//!
//! Les valeurs attendues ont été relevées le 2026-12-02, au moment où un test différentiel
//! montrait le parseur natif identique à l'ancien `LogParser` TypeScript sous QuickJS sur ces
//! mêmes entrées, juste avant le retrait de QuickJS. Un écart ici est donc un changement de
//! comportement du parseur : s'il est voulu, relever les nouvelles valeurs dans le message d'échec.

use overlay_engine::model::LogEntry;
use overlay_engine::LogParserEngine;

const LOGS: &[&str] = &[
    "wakfu.log",
    "ignemikhal_protection_pourpre.log",
    "watchlist_boss_sans_ligne_ko.log",
];

fn read_lines(path: &str) -> Vec<String> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{path} : {e}"));
    String::from_utf8_lossy(&bytes)
        .split('\n')
        .map(str::to_string)
        .collect()
}

fn run(lines: &[String], batch: usize) -> Vec<LogEntry> {
    let engine = LogParserEngine::new();
    lines
        .chunks(batch)
        .flat_map(|chunk| engine.parse_lines(chunk))
        .collect()
}

const BATCHES: [usize; 4] = [1, 7, 500, 2000];

/// FNV-1a 64 bits : stable d'une version de Rust à l'autre, contrairement à `DefaultHasher`.
fn fingerprint(entries: &[LogEntry]) -> (usize, u64) {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for entry in entries {
        for byte in format!(
            "{entry:?}
"
        )
        .bytes()
        {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    (entries.len(), hash)
}

fn fingerprints(lines: &[String]) -> [(usize, u64); 4] {
    BATCHES.map(|batch| fingerprint(&run(lines, batch)))
}

/// Lignes synthétiques tirées d'un générateur déterministe : cas rares absents des logs réels
/// (espaces exotiques, échanges, invocations, transformations, statuts, en-têtes mal formés).
fn synthetic_lines(count: usize) -> Vec<String> {
    const NAMES: &[&str] = &[
        "Alice",
        "Bob",
        "Bouftou",
        "Ignemikhal",
        "Elitir",
        "Bob Junior",
        "Tofu Royal",
        " Alice ",
        "\u{FEFF}Alice",
        "Al\u{A0}ice",
    ];
    const SPELLS: &[&str] = &[
        "Flèche",
        "Coup",
        "Protection pourpre",
        "Marque eting",
        "Ronce",
    ];
    const TAGS: &[&str] = &[
        "",
        " (Feu)",
        " (Neutre) (Protection pourpre)",
        " (Parade !)",
        " (Retour de flamme)",
        " (Ronce) (Air)",
        " (Lumière)",
        "x",
        " (Marque eting)",
        " ( Retour de flamme )",
    ];
    const NUMS: &[&str] = &["12", "1 234", "1\u{202F}000", "7", "1\u{A0}5"];
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut lines = Vec::with_capacity(count);
    let mut ms: u64 = 0;
    for _ in 0..count {
        ms += [0, 3, 40, 300, 700, 1500][next(6)];
        let time = format!(
            "{:02}:{:02}:{:02},{:03}",
            (ms / 3_600_000) % 24,
            (ms / 60_000) % 60,
            (ms / 1000) % 60,
            ms % 1000
        );
        let a = NAMES[next(NAMES.len())];
        let b = NAMES[next(NAMES.len())];
        let spell = SPELLS[next(SPELLS.len())];
        let tag = TAGS[next(TAGS.len())];
        let num = NUMS[next(NUMS.len())];
        let fight = [1, 2, -3][next(3)];
        let content = match next(30) {
            0 => format!("[Information (combat)] {a} lance le sort {spell}"),
            1 => format!("[Information (combat)] {a} lance le sort {spell} (Critiques)"),
            2 | 3 => format!("[Information (combat)] {a}: -{num} PV{tag}"),
            4 => format!("[Information (combat)] {a}: +{num} PV{tag}"),
            5 => format!("[Information (combat)] {a}: {num} Armure{tag}"),
            6 => format!("[Information (combat)] {a}: {spell} (Niv. {num})"),
            7 => format!("[Information (combat)] {a}: n'est plus sous l'emprise de '{spell}'."),
            8 => format!("[Information (combat)] {a}: Invoque un(e) {b}"),
            9 => format!("[Information (combat)] {a}: Invoque une créature du {spell}"),
            10 => format!("New summon with id {}", next(100)),
            11 => format!(
                "[_FL_] fightId={fight} {b} breed : {} [{}] isControlledByAI={} obstacleId : -1 join the fight at {{x}}",
                next(20),
                next(8),
                next(2) == 0
            ),
            12 => format!("[Information (combat)] {a} est KO !"),
            13 => format!("[Information (combat)] {a} est hors-combat !"),
            14 => format!("[Information (combat)] {a}: disparaît"),
            15 => format!("[Information (combat)] {a}: transformé en {b} !"),
            16 => format!("[FIGHT] End fight with id {fight}"),
            17 => format!("[DEATH] Lancement de l'occupation pour le joueur {a} xyz"),
            18 => format!(
                "[Trade] le joueur {a} donne : {} K ; {num}x {spell} (refId=1) 2 x Bois (refId=-4) le joueur {b} donne :3K;",
                next(50)
            ),
            19 => format!("[Trade] le joueur {a} donne : 5 K ; 1x Fer (refId=2)"),
            20 => format!("[Information (jeu)] Vous avez gagné {num} kamas."),
            21 => format!("[Information (jeu)] Vous avez ramassé {num}x {spell} ."),
            22 => format!("[Information (jeu)] Vous avez perdu {num}x {spell}"),
            23 => format!("[Information (jeu)] Le challenge \"{spell}\" est réussi."),
            24 => format!("[Information (combat)] {a} : +{num} points d'XP."),
            25 => format!("[Guilde] {a} : salut {b}"),
            26 => format!("[Recrutement (FR)] {a} : cherche {spell}"),
            27 => "[Information (combat)] 3 secondes reportées pour le tour suivant.".to_string(),
            28 => "Lancement de l'occupation MARKET sur la board 12".to_string(),
            _ => "CREATION DU COMBAT".to_string(),
        };
        let level = ["INFO", "INFO", "INFO", "WARN"][next(4)];
        lines.push(format!(
            "{level} {time} [AWT-EventQueue-0] (aEt:1) - {content}"
        ));
        match next(12) {
            0 => lines.push(format!("  suite {spell} (refId=9)  ")),
            1 => lines.push(String::new()),
            2 => lines.push(format!(
                "{level} {time} [AWT-EventQueue-0] (aEt:1) - {content}\r"
            )),
            _ => {}
        }
    }
    lines
}

/// Message d'échec : les valeurs relevées, prêtes à recopier si le changement est voulu.
const RELEVE: &str = "sortie du parseur modifiée (nombre d'entrées, empreinte) par taille de lot";

#[test]
fn sortie_figee_sur_des_lignes_synthetiques() {
    let actual = fingerprints(&synthetic_lines(20_000));
    assert_eq!(
        actual,
        [
            (0x2bb6, 0xa680_6649_6c2c_abfe),
            (0x2a8e, 0x4224_6b84_92c2_4fbe),
            (0x2a63, 0x7789_8543_8e11_caf3),
            (0x2a63, 0x7789_8543_8e11_caf3),
        ],
        "{RELEVE} : {actual:#x?}"
    );
}

#[test]
fn sortie_figee_sur_les_logs_de_test() {
    let actual: Vec<[(usize, u64); 4]> = LOGS
        .iter()
        .map(|name| {
            fingerprints(&read_lines(&format!(
                "{}/tests/{name}",
                env!("CARGO_MANIFEST_DIR")
            )))
        })
        .collect();
    // Ces trois logs ne coupent aucun enregistrement multi-lignes : la taille de lot n'y change rien.
    assert_eq!(
        actual,
        [
            [(0x111f, 0xc048_97ee_42ee_9ecf); 4],
            [(0x5bb, 0xd6e1_090b_f1d2_5af7); 4],
            [(0x7, 0x5beb_c606_5ca8_ab07); 4],
        ],
        "{RELEVE} : {actual:#x?}"
    );
}
