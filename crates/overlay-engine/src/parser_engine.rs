//! Enveloppe du parseur natif ([`crate::log_parser::LogParser`]) : le pont entre les
//! `LineBatch` d'`overlay-ingest` et l'agrégation de session ([`crate::session::Engine`]).
//!
//! Remplace l'ancien `LogParser` TypeScript exécuté sous QuickJS (retiré le 2026-12-02, après un
//! test différentiel qui a donné les mêmes entrées sur les logs de test et sur 20 000 lignes
//! synthétiques, pour des lots de 1 à 2 000 lignes). L'API est restée la même (`&self`, catalogue
//! remplaçable en place) pour ne rien changer chez les appelants.

use std::sync::{Arc, Mutex, MutexGuard};

use arc_swap::ArcSwap;

use crate::catalog::CatalogIndex;
use crate::log_parser::LogParser;
use crate::model::LogEntry;

/// Erreur du moteur de parsing — **aucune variante** : le parseur natif ne peut pas échouer (une
/// ligne qu'il ne comprend pas est simplement ignorée). Le type reste pour la signature publique
/// d'[`crate::session::Engine`] (`new`, `ingest_batch`), que ses appelants traitent déjà comme
/// faillible ; une valeur de ce type ne peut pas exister.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {}

/// Parseur ligne à ligne et catalogue qu'il consulte. Ne connaît **que** le parsing — la
/// sémantique `is_initial_load` / reset (§5.3) est gérée par [`crate::session::Engine`], qui
/// enveloppe celui-ci ; voir sa documentation pour l'explication complète.
pub struct LogParserEngine {
    /// `Mutex` pour garder l'API en `&self` ; jamais contendu (un seul thread moteur, §3).
    parser: Mutex<LogParser>,
    /// Catalogue consulté par le garde-fou « monstre connu » du parseur — `Arc<ArcSwap<_>>` :
    /// `set_catalog` le met à jour EN PLACE et la fermeture lit la version courante à chaque appel.
    catalog: Arc<ArcSwap<CatalogIndex>>,
}

impl Default for LogParserEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LogParserEngine {
    pub fn new() -> Self {
        let catalog = Arc::new(ArcSwap::from_pointee(CatalogIndex::default()));
        // Miroir de `StatsStoreService` côté site (`isKnownMonsterName`) : seule façon de protéger
        // un vrai monstre qui se révèle en cours de combat (mimique, brèche) contre le repli
        // « invocation sans annonce » du parseur — sans ce garde-fou, N'IMPORTE QUEL combattant qui
        // rejoint dans la fenêtre suivant une annonce d'invocation SANS RAPPORT se voit attribuer
        // `summonedBy` à tort (retour utilisateur 2026-09-02, voir `session.rs::upsert_fighter`).
        let catalog_for_closure = Arc::clone(&catalog);
        let parser = LogParser::new(Box::new(move |name: &str| {
            catalog_for_closure
                .load()
                .find_monster_icon(name, None)
                .is_some()
        }));
        Self {
            parser: Mutex::new(parser),
            catalog,
        }
    }

    fn parser(&self) -> MutexGuard<'_, LogParser> {
        // Un panic sous le verrou ne laisse rien d'incohérent qui vaille de tout arrêter : le
        // parseur se resynchronise de lui-même sur les lignes suivantes.
        self.parser
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Remplace le catalogue consulté par le garde-fou « monstre connu » — appelé par
    /// `crate::session::Engine::set_catalog`, lui-même relayé par l'hôte (`overlay-ui`) à chaque
    /// (re)chargement du catalogue. Un catalogue vide (valeur initiale) ne fait échouer aucun
    /// combat : le garde-fou ne protège simplement personne tant qu'il n'a rien à consulter.
    pub fn set_catalog(&self, catalog: Arc<CatalogIndex>) {
        self.catalog.store(catalog);
    }

    /// Analyse un lot de lignes déjà lues (voir `overlay_ingest::LineBatch::lines`) et vide dans
    /// la foulée l'éventuel enregistrement multi-lignes en attente (sans effet si rien n'attendait).
    pub fn parse_lines(&self, lines: &[String]) -> Vec<LogEntry> {
        let mut parser = self.parser();
        let mut entries: Vec<LogEntry> = lines
            .iter()
            .flat_map(|line| line.split('\n'))
            .filter_map(|line| parser.parse_line(line))
            .collect();
        entries.extend(parser.flush());
        entries
    }

    /// Réinitialise tout l'état interne du parser — à appeler au début d'une nouvelle « session »
    /// de lecture (reconnexion ou rotation, jamais au milieu d'un rattrapage qui continuerait sur
    /// plusieurs lots, voir [`crate::session::Engine`]).
    pub fn reset(&self) {
        self.parser().reset();
    }

    /// Fait oublier au parser un combat qui n'aura jamais son `[FIGHT] End fight` (client fermé en
    /// plein combat) — voir [`crate::session::Engine::ingest_batch`], qui l'appelle pour chaque
    /// combat qu'il suspend. Sans cela, le parser continue de désigner ce combat fantôme comme seul
    /// combat actif et lui rattache toute ligne sans nom (butin, gain de kamas hors combat).
    pub fn close_fight(&self, fight_id: i64) {
        self.parser().close_fight(fight_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LogEntry;

    /// Lignes réelles (format vendu, mêmes textes que `log-parser.spec.ts` côté web — voir son test
    /// "identifie une invocation SANS aucune annonce 'Invoque' détectable") : "SorHon" fait tomber
    /// des "Rocher" au sol via `INVOCATION_INSTANTIATED_RE`, SANS annonce "X: Invoque ..." — le seul
    /// repli qu'`garde-fou « monstre connu »` doit pouvoir bloquer si "Rocher" est un vrai monstre
    /// catalogué (voir `LogParserEngine::new`).
    fn lignes_sorhon_rocher() -> Vec<String> {
        [
            " INFO 10:00:00,000 [T] (a:1) - [_FL_] fightId=1 Oumbra breed : 4 [1] isControlledByAI=false obstacleId : -1 join the fight at {P}",
            " INFO 10:00:00,001 [T] (a:1) - [_FL_] fightId=1 SorHon breed : 10 [-1] isControlledByAI=true obstacleId : -1 join the fight at {P}",
            " INFO 10:00:01,000 [T] (a:1) - [Information (combat)] SorHon lance le sort Effondrement",
            " INFO 10:00:01,090 [T] (eXG:105) - Instanciation d'une nouvelle invocation avec un id de 2",
            " INFO 10:00:01,091 [T] (a:1) - [_FL_] fightId=1 Rocher breed : 5875 [2] isControlledByAI=true obstacleId : 8 join the fight at {P}",
        ]
        .into_iter()
        .map(str::to_string)
        .collect()
    }

    fn rocher_summoned_by(entries: &[LogEntry]) -> Option<String> {
        for entry in entries {
            if let LogEntry::FighterJoined {
                name, summoned_by, ..
            } = entry
            {
                if name == "Rocher" {
                    return summoned_by.clone();
                }
            }
        }
        None
    }

    /// Lignes d'un combat à deux Grokoko et un allié du joueur, avec des relancers du même sort —
    /// les horodatages sont ceux du test, les textes ceux du log réel.
    fn lignes_relancers(delta_ms: u32) -> Vec<String> {
        let t = |ms: u32| format!("10:00:{:02},{:03}", ms / 1000, ms % 1000);
        [
            format!(" INFO {} [T] (a:1) - [_FL_] fightId=1 Oumbra breed : 15 [1] isControlledByAI=false obstacleId : -1 join the fight at {{P}}", t(0)),
            format!(" INFO {} [T] (a:1) - [_FL_] fightId=1 Grokoko breed : 4728 [-2] isControlledByAI=true obstacleId : -1 join the fight at {{P}}", t(1)),
            format!(" INFO {} [T] (a:1) - [Information (combat)] Oumbra lance le sort Croc-en-jambe", t(1000)),
            format!(" INFO {} [T] (a:1) - [Information (combat)] Grokoko: -105 PV (Terre)", t(1500)),
            format!(" INFO {} [T] (a:1) - [Information (combat)] Oumbra lance le sort Croc-en-jambe", t(1000 + delta_ms)),
            format!(" INFO {} [T] (a:1) - [Information (combat)] 61 secondes reportées pour le tour suivant.", t(5000)),
        ]
        .into_iter()
        .collect()
    }

    fn casts(entries: &[LogEntry]) -> usize {
        entries
            .iter()
            .filter(|e| matches!(e, LogEntry::SpellCast { .. }))
            .count()
    }

    /// Modification locale du parseur vendu (voir `SPELL_CAST_DEDUPE_WINDOW_MS` dans
    /// `log-parser.ts`) : un relancer réel du même sort à 724 ms (le plus rapide observé sur le log
    /// de parité) n'est plus avalé comme doublon multi-compte ; une copie d'un second client à
    /// 452 ms (la plus tardive observée) l'est toujours.
    #[test]
    fn un_relancer_rapide_du_meme_sort_nest_plus_deduplique() {
        let engine = LogParserEngine::new();
        let entries = engine.parse_lines(&lignes_relancers(724));
        assert_eq!(casts(&entries), 2, "relancer réel à 724 ms");

        engine.reset();
        let entries = engine.parse_lines(&lignes_relancers(452));
        assert_eq!(casts(&entries), 1, "copie multi-compte à 452 ms");
    }

    /// Ajout local : « N secondes reportées pour le tour suivant. » devient `TurnEnded`, rattaché
    /// au combat courant, avec les secondes reportées.
    #[test]
    fn la_fin_de_tour_du_joueur_est_un_evenement_rattache_au_combat() {
        let engine = LogParserEngine::new();
        let entries = engine.parse_lines(&lignes_relancers(724));
        let turn_ended = entries
            .iter()
            .find(|e| matches!(e, LogEntry::TurnEnded { .. }))
            .expect("un TurnEnded");
        assert_eq!(
            *turn_ended,
            LogEntry::TurnEnded {
                time: "10:00:05,000".to_string(),
                carried_seconds: 61,
                fight_id: Some(1),
            }
        );
    }

    /// Deux combats concurrents (multi-compte) contre des monstres du même nom : le combat 2
    /// démarre — rafale de jointures — pendant que le combat 1 est en cours. Un dégât du combat 1
    /// sur une cible ambiguë (« Grokoko » est dans les deux) doit rester dans le combat 1, crédité
    /// à son lanceur, et non partir dans le combat 2 où personne n'a encore agi — ce qui y créait
    /// un attaquant « Inconnu » (bug réel du 2026-09-22, voir `mostRecentlyActiveFight`).
    fn lignes_deux_combats_concurrents() -> Vec<String> {
        [
            " INFO 10:00:00,000 [T] (a:1) - [_FL_] fightId=1 Zoroark breed : 15 [1] isControlledByAI=false obstacleId : -1 join the fight at {P}",
            " INFO 10:00:00,001 [T] (a:1) - [_FL_] fightId=1 Grokoko breed : 4728 [-2] isControlledByAI=true obstacleId : -1 join the fight at {P}",
            " INFO 10:00:01,000 [T] (a:1) - [Information (combat)] Zoroark lance le sort Croc-en-jambe",
            " INFO 10:00:01,050 [T] (a:1) - [_FL_] fightId=2 Canis breed : 4 [3] isControlledByAI=false obstacleId : -1 join the fight at {P}",
            " INFO 10:00:01,051 [T] (a:1) - [_FL_] fightId=2 Grokoko breed : 4728 [-4] isControlledByAI=true obstacleId : -1 join the fight at {P}",
            " INFO 10:00:01,100 [T] (a:1) - [Information (combat)] Grokoko: -105 PV (Terre)",
            " INFO 10:00:02,000 [T] (a:1) - [Information (combat)] Canis lance le sort Morsure",
            " INFO 10:00:02,100 [T] (a:1) - [Information (combat)] Grokoko: -77 PV (Feu)",
        ]
        .into_iter()
        .map(str::to_string)
        .collect()
    }

    #[test]
    fn un_degat_sur_cible_ambigue_reste_dans_le_combat_ou_quelquun_a_agi() {
        let engine = LogParserEngine::new();
        let entries = engine.parse_lines(&lignes_deux_combats_concurrents());
        let damages: Vec<(Option<i64>, String, i64)> = entries
            .iter()
            .filter_map(|e| match e {
                LogEntry::Damage {
                    fight_id,
                    attacker,
                    amount,
                    ..
                } => Some((*fight_id, attacker.clone(), *amount)),
                _ => None,
            })
            .collect();
        assert_eq!(
            damages,
            vec![
                (Some(1), "Zoroark".to_string(), 105),
                (Some(2), "Canis".to_string(), 77),
            ]
        );
    }

    /// Passif Sacrieur « Retour de flamme » : PV que le Sacrieur s'inflige lui-même — jamais un dégât
    /// infligé (même juste après un sort de ce Sacrieur, dernier lanceur), mais un soin NÉGATIF
    /// crédité au Sacrieur, libellé du nom du passif.
    #[test]
    fn le_retour_de_flamme_du_sacrieur_est_un_soin_negatif() {
        let engine = LogParserEngine::new();
        let lignes: Vec<String> = [
            " INFO 10:00:00,000 [T] (a:1) - [_FL_] fightId=1 Oumbra breed : 11 [1] isControlledByAI=false obstacleId : -1 join the fight at {P}",
            " INFO 10:00:00,001 [T] (a:1) - [_FL_] fightId=1 Grokoko breed : 10 [-1] isControlledByAI=true obstacleId : -1 join the fight at {P}",
            " INFO 10:00:01,000 [T] (a:1) - [Information (combat)] Oumbra lance le sort Assaut",
            " INFO 10:00:01,100 [T] (a:1) - [Information (combat)] Grokoko: -188 PV (Feu)",
            " INFO 10:00:01,200 [T] (a:1) - [Information (combat)] Oumbra: -94 PV (Feu) (Retour de flamme)",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        let entries = engine.parse_lines(&lignes);
        let damages: Vec<(String, String, i64)> = entries
            .iter()
            .filter_map(|e| match e {
                LogEntry::Damage {
                    attacker,
                    target,
                    amount,
                    ..
                } => Some((attacker.clone(), target.clone(), *amount)),
                _ => None,
            })
            .collect();
        assert_eq!(
            damages,
            vec![("Oumbra".to_string(), "Grokoko".to_string(), 188)]
        );
        let heals: Vec<(String, String, String, i64)> = entries
            .iter()
            .filter_map(|e| match e {
                LogEntry::Heal {
                    attacker,
                    target,
                    spell,
                    amount,
                    ..
                } => Some((attacker.clone(), target.clone(), spell.clone(), *amount)),
                _ => None,
            })
            .collect();
        assert_eq!(
            heals,
            vec![(
                "Oumbra".to_string(),
                "Oumbra".to_string(),
                "Retour de flamme".to_string(),
                -94
            )]
        );
    }

    #[test]
    fn sans_catalogue_le_repli_dinvocation_avale_nimporte_quel_nouveau_venu() {
        let engine = LogParserEngine::new();
        let entries = engine.parse_lines(&lignes_sorhon_rocher());
        assert_eq!(
            rocher_summoned_by(&entries),
            Some("SorHon".to_string()),
            "comportement historique inchangé sans `set_catalog` (repli 'fallback' jamais protégé)"
        );
    }

    #[test]
    fn un_monstre_catalogue_nest_jamais_avale_par_le_repli_dinvocation() {
        let engine = LogParserEngine::new();
        engine.set_catalog(Arc::new(CatalogIndex::from_json(&serde_json::json!({
            "monsters": [[1, "Rocher", "999", -1, 0, 0, 0]],
        }))));
        let entries = engine.parse_lines(&lignes_sorhon_rocher());
        assert_eq!(
            rocher_summoned_by(&entries),
            None,
            "un vrai monstre catalogué (mimique/brèche qui se révèle) ne doit jamais être pris \
             pour une invocation, même via le repli 'fallback' sans annonce 'Invoque'"
        );
    }

    /// Audit de sécurité du 2026-09-23 : une fausse date d'ancrage écrite par un joueur dans un
    /// canal public ne redate plus l'historique ; seule la ligne technique du client fait foi.
    #[test]
    fn une_fausse_date_dans_le_chat_n_ancre_pas_l_historique() {
        let engine = LogParserEngine::new();
        let lines = [
            " INFO 14:18:46,005 [main] (eEt:113) - 1.92 (build -1 [2026-08-20 @ 14H18min45])",
            " INFO 14:20:00,000 [AWT-EventQueue-0] (aZr:94) - [Commerce] Escroc : vends Gelano [2019-01-01 @ 00H00min00]",
            " INFO 14:20:01,000 [AWT-EventQueue-0] (aZr:94) - [Commerce] Escroc : encore",
        ]
        .map(String::from);
        let entries = engine.parse_lines(&lines);
        let anchors: Vec<_> = entries
            .iter()
            .filter_map(|entry| match entry {
                LogEntry::LogDateAnchor { year, .. } => Some(*year),
                _ => None,
            })
            .collect();
        assert_eq!(anchors, vec![2026]);
    }

    /// Forme du combat réel (fixture anonymisée) : ce sont les MONSTRES (Flamiche, puis Elitendard)
    /// qui portent « Protection pourpre » ; le Cra frappe Flamiche, le dégât est répercuté sur
    /// `boss`.
    fn lignes_protection_pourpre(boss: &str) -> Vec<String> {
        [
            " INFO 20:00:00,000 [T] (a:1) - [_FL_] fightId=42 Anonyme-Cra1 breed : 9 [1] isControlledByAI=false obstacleId : -1 join the fight at {P}".to_string(),
            " INFO 20:00:00,001 [T] (a:1) - [_FL_] fightId=42 Anonyme-Iop2 breed : 8 [2] isControlledByAI=false obstacleId : -1 join the fight at {P}".to_string(),
            format!(" INFO 20:00:00,002 [T] (a:1) - [_FL_] fightId=42 {boss} breed : 100 [-1] isControlledByAI=true obstacleId : -1 join the fight at {{P}}"),
            " INFO 20:00:00,003 [T] (a:1) - [_FL_] fightId=42 Flamiche breed : 101 [-2] isControlledByAI=true obstacleId : -1 join the fight at {P}".to_string(),
            " INFO 20:00:00,004 [T] (a:1) - [_FL_] fightId=42 Elitendard breed : 102 [-3] isControlledByAI=true obstacleId : -1 join the fight at {P}".to_string(),
            " INFO 20:00:01,000 [T] (a:1) - [Information (combat)] Flamiche: Protection pourpre (Niv. 1)".to_string(),
            " INFO 20:00:01,001 [T] (a:1) - [Information (combat)] Elitendard: Protection pourpre (Niv. 1)".to_string(),
            " INFO 20:00:05,000 [T] (a:1) - [Information (combat)] Anonyme-Cra1 lance le sort Flèche ardente".to_string(),
            " INFO 20:00:05,100 [T] (a:1) - [Information (combat)] Flamiche: -300 PV (Feu)".to_string(),
            format!(" INFO 20:00:05,101 [T] (a:1) - [Information (combat)] {boss}: -150 PV (Feu) (Protection pourpre)"),
        ]
        .into_iter()
        .collect()
    }

    fn degats_sur(entries: &[LogEntry], cible: &str) -> Vec<(String, String)> {
        entries
            .iter()
            .filter_map(|e| match e {
                LogEntry::Damage {
                    target,
                    attacker,
                    spell,
                    ..
                } if target == cible => Some((attacker.clone(), spell.clone())),
                _ => None,
            })
            .collect()
    }

    /// Règle de mécanique de combat (`FightParseState::resolve_ignemikhal`) : contre
    /// Ignemikhal, le dégât répercuté par « Protection pourpre » est crédité au lanceur du sort
    /// précédent, pas au dernier monstre à avoir reçu le passif.
    #[test]
    fn protection_pourpre_est_creditee_au_lanceur_contre_ignemikhal() {
        let engine = LogParserEngine::new();
        let entries = engine.parse_lines(&lignes_protection_pourpre("Ignemikhal"));
        assert_eq!(
            degats_sur(&entries, "Ignemikhal"),
            vec![("Anonyme-Cra1".to_string(), "Protection pourpre".to_string())]
        );
    }

    /// Sans Ignemikhal dans le combat, la règle reste inactive : résolution générique inchangée.
    #[test]
    fn protection_pourpre_reste_generique_sans_ignemikhal() {
        let engine = LogParserEngine::new();
        let entries = engine.parse_lines(&lignes_protection_pourpre("Autre Boss"));
        assert_eq!(
            degats_sur(&entries, "Autre Boss"),
            vec![("Elitendard".to_string(), "Protection pourpre".to_string())]
        );
    }

    /// Combat réel contre Ignemikhal (`tests/ignemikhal_protection_pourpre.log`, même fixture que
    /// `tests/logs/fr/` côté web) : tous les dégâts répercutés vont à des joueurs, jamais à un
    /// monstre porteur du passif — mêmes totaux que `ignemikhal.mechanic.spec.ts`.
    #[test]
    fn protection_pourpre_sur_le_combat_reel() {
        let engine = LogParserEngine::new();
        let lignes: Vec<String> = include_str!("../tests/ignemikhal_protection_pourpre.log")
            .lines()
            .map(str::to_string)
            .collect();
        let entries = engine.parse_lines(&lignes);
        let mut par_attaquant = std::collections::BTreeMap::<String, i64>::new();
        let mut nombre = 0;
        for entry in &entries {
            if let LogEntry::Damage {
                target,
                attacker,
                spell,
                amount,
                ..
            } = entry
            {
                if target == "Ignemikhal" && spell == "Protection pourpre" {
                    nombre += 1;
                    *par_attaquant.entry(attacker.clone()).or_default() += amount;
                }
            }
        }
        // 111 répercussions dans le fichier, dont 9 copies d'un second client dédoublonnées — 6
        // portent une heure antérieure à la copie déjà lue (écart absolu, voir `isDuplicate`).
        assert_eq!(nombre, 102);
        let attendu: std::collections::BTreeMap<String, i64> = [
            ("Anonyme-Roublard1", 169_742),
            ("Anonyme-Sram1", 110_747),
            ("Anonyme-Pandawa1", 3_380),
            ("Anonyme-Ecaflip1", 1_063),
            ("Anonyme-Feca1", 452),
            ("Anonyme-Eniripsa1", 100),
        ]
        .into_iter()
        .map(|(nom, total)| (nom.to_string(), total))
        .collect();
        assert_eq!(par_attaquant, attendu);
    }

    /// Lignes de combat au format du log (même forme que `log-parser.spec.ts` côté web, section
    /// « effets suivis par porteur ») : `(heure, texte)` pour `[Information (combat)]`, ou une
    /// jointure `[_FL_]` quand le texte commence par `JOIN `.
    fn lignes_effets(lignes: &[(&str, &str)]) -> Vec<String> {
        lignes
            .iter()
            .enumerate()
            .map(|(i, (heure, texte))| match texte.strip_prefix("JOIN ") {
                Some(reste) => {
                    let (nom, ia) = reste.rsplit_once(' ').expect("JOIN <nom> <ia>");
                    format!(" INFO {heure} [T] (a:1) - [_FL_] fightId=7 {nom} breed : 1 [{i}] isControlledByAI={ia} obstacleId : -1 join the fight at {{P}}")
                }
                None => format!(" INFO {heure} [T] (a:1) - [Information (combat)] {texte}"),
            })
            .collect()
    }

    fn attaquants(entries: &[LogEntry]) -> Vec<(String, String, String)> {
        entries
            .iter()
            .filter_map(|e| match e {
                LogEntry::Damage {
                    target, attacker, ..
                } => Some(("dégât".to_string(), target.clone(), attacker.clone())),
                LogEntry::Heal {
                    target, attacker, ..
                } => Some(("soin".to_string(), target.clone(), attacker.clone())),
                _ => None,
            })
            .collect()
    }

    /// Effets suivis par porteur (report du correctif web du 2026-09-30) : une nouvelle pose
    /// n'écrase plus la précédente, l'expiration chez un porteur n'efface plus les autres, et un
    /// statut posé par un joueur qui se propage d'un monstre à l'autre revient au joueur.
    #[test]
    fn les_effets_sont_suivis_par_porteur() {
        let engine = LogParserEngine::new();
        let lignes = lignes_effets(&[
            ("20:00:00,000", "JOIN Anonyme-Ouginak1 false"),
            ("20:00:00,001", "JOIN Anonyme-Eniripsa1 false"),
            ("20:00:00,002", "JOIN Anonyme-Pandawa1 false"),
            ("20:00:00,003", "JOIN Anonyme-Sram1 false"),
            ("20:00:00,004", "JOIN Anonyme-Roublard1 false"),
            ("20:00:00,005", "JOIN Grokoko true"),
            ("20:00:00,006", "JOIN Grokokolantha true"),
            // Hachure : la pose sur Grokokolantha n'écrase pas celle sur Grokoko.
            ("20:43:26,452", "Anonyme-Ouginak1 lance le sort Hachure"),
            ("20:43:27,271", "Grokoko: Hachure (Niv. 8)"),
            ("20:43:34,161", "Grokokolantha lance le sort Divine Koko"),
            ("20:43:34,958", "Grokokolantha: Hachure (Niv. 8)"),
            ("20:43:35,701", "Grokoko: -188 PV (Terre) (Hachure)"),
            // Marque eting : l'expiration chez le Sram n'efface pas celle du Pandawa.
            (
                "21:48:34,553",
                "Anonyme-Eniripsa1 lance le sort Feu gardien",
            ),
            ("21:48:36,368", "Anonyme-Pandawa1: Marque eting (Niv. 170)"),
            (
                "21:52:37,000",
                "Anonyme-Eniripsa1 lance le sort Feu gardien",
            ),
            ("21:52:37,959", "Anonyme-Sram1: Marque eting (Niv. 170)"),
            (
                "21:53:01,100",
                "Anonyme-Sram1: n'est plus sous l'emprise de 'Marque eting'",
            ),
            ("21:58:00,000", "Anonyme-Pandawa1 lance le sort Chamrak"),
            (
                "22:01:51,471",
                "Anonyme-Pandawa1: +2 638 PV (Feu) (Marque eting)",
            ),
            // Bombe collante posée par le Roublard sur Grokoko, qui touche Grokokolantha.
            (
                "22:10:00,000",
                "Anonyme-Roublard1 lance le sort Bombe collante (Critiques)",
            ),
            ("22:10:00,500", "Grokoko: Bombe collante (Niv. 98)"),
            ("22:10:05,000", "Grokoko lance le sort Coup d'Koko"),
            (
                "22:10:10,000",
                "Grokokolantha: -1 585 PV (Feu) (Bombe collante)",
            ),
        ]);
        let entries = engine.parse_lines(&lignes);
        let attendu = |k: &str, cible: &str, auteur: &str| {
            (k.to_string(), cible.to_string(), auteur.to_string())
        };
        assert_eq!(
            attaquants(&entries),
            vec![
                attendu("dégât", "Grokoko", "Anonyme-Ouginak1"),
                attendu("soin", "Anonyme-Pandawa1", "Anonyme-Eniripsa1"),
                attendu("dégât", "Grokokolantha", "Anonyme-Roublard1"),
            ]
        );
    }
}
