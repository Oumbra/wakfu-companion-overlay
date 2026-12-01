//! **Lignes de réussite de quête** (2026-11-30) — `! Achievement unlocked ! : <id> on <date>
//! (server time)`, reconnues ici en Rust (comme les lignes de coupure du client) plutôt que dans
//! le parser JS partagé avec le site, qui ne les connaît pas.
//!
//! ```text
//!  INFO 13:26:33,092 [AWT-EventQueue-0] (bfK:356) - ! Achievement unlocked ! : 5259 on Mon Nov 30 14:26:35 CET 2026 (server time)
//! ```
//!
//! Le jeu écrit une ligne **par personnage** qui réussit, à quelques millisecondes d'écart quand
//! le titulaire et ses héros rendent la quête ensemble : [`BurstCollector`] les regroupe en une
//! rafale (même quête, moins de [`BURST_WINDOW_MS`] entre la première et la dernière).

use crate::log_time::{time_of_day_ms, utc_ms_from_civil};

const MARKER: &str = "! Achievement unlocked ! : ";

/// Écart maximal (heure locale de la ligne) entre la première et la dernière ligne d'une rafale.
pub const BURST_WINDOW_MS: i64 = 2_000;

/// Une ligne de réussite lue dans `wakfu.log`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AchievementLine {
    pub quest_id: i64,
    /// Heure de la ligne dans la journée (ms), horloge du poste — pour regrouper.
    pub line_ms: Option<i64>,
    /// Instant serveur (ms UTC) écrit dans la ligne, s'il est lisible.
    pub server_ms: Option<i64>,
}

/// Reconnaît une ligne de réussite.
pub fn parse_line(line: &str) -> Option<AchievementLine> {
    let start = line.find(MARKER)? + MARKER.len();
    let rest = &line[start..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let quest_id = digits.parse().ok()?;
    let line_ms = line_time_ms(line);
    let server_ms = rest
        .split_once(" on ")
        .and_then(|(_, date)| parse_server_date(date));
    Some(AchievementLine {
        quest_id,
        line_ms,
        server_ms,
    })
}

/// Écart maximal entre la dernière ligne d'une rafale et la fin du combat qui la rend : le jeu
/// écrit les réussites quelques millisecondes avant `[FIGHT] End fight with id …`, mais parfois
/// bien plus tard : 1 367 ms relevées le 2026-12-01 (combat 1632070267, quête 3874), la réussite
/// restait alors « hors combat » et allait à un autre personnage connecté.
pub const FIGHT_END_WINDOW_MS: i64 = 3_000;

const FIGHT_END_MARKER: &str = "[FIGHT] End fight with id ";

/// Reconnaît la ligne de fin de combat : `(fight_id, heure de la ligne dans la journée)`.
pub fn parse_fight_end(line: &str) -> Option<(i64, Option<i64>)> {
    let start = line.find(FIGHT_END_MARKER)? + FIGHT_END_MARKER.len();
    let digits: String = line[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let fight_id = digits.parse().ok()?;
    Some((fight_id, line_time_ms(line)))
}

/// Heure d'une ligne brute dans la journée (ms).
pub fn line_time_ms(line: &str) -> Option<i64> {
    line.split_whitespace().nth(1).and_then(time_of_day_ms)
}

/// Message de chat qui suit la ligne de réussite d'une vraie quête — absent pour un succès
/// caché ou interne.
pub fn is_quest_success_message(line: &str) -> bool {
    line.contains("[Information (jeu)] Vous avez réussi la quête ")
}

/// `Mon Nov 30 14:26:35 CET 2026 (server time)` → instant UTC. Les serveurs du jeu sont à
/// l'heure de Paris : seuls CET, CEST, UTC et GMT sont reconnus.
fn parse_server_date(text: &str) -> Option<i64> {
    let mut parts = text.split_whitespace();
    let _weekday = parts.next()?;
    let month = match parts.next()? {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let day: i64 = parts.next()?.parse().ok()?;
    let mut clock = parts.next()?.split(':');
    let hours: i64 = clock.next()?.parse().ok()?;
    let minutes: i64 = clock.next()?.parse().ok()?;
    let seconds: i64 = clock.next()?.parse().ok()?;
    let offset_hours = match parts.next()? {
        "CET" => 1,
        "CEST" => 2,
        "UTC" | "GMT" => 0,
        _ => return None,
    };
    let year: i64 = parts.next()?.parse().ok()?;
    let ms_of_day = ((hours * 60 + minutes) * 60 + seconds) * 1000;
    Some(utc_ms_from_civil(year, month, day, ms_of_day) - offset_hours * 3_600_000)
}

/// Une rafale de réussites d'une même quête.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestBurst {
    pub quest_id: i64,
    /// Instant serveur de la première ligne (ms UTC) — à défaut, l'heure du poste.
    pub at_ms: i64,
    /// Nombre de lignes : de personnages qui ont réussi.
    pub count: u32,
    /// Le combat dont la fin a suivi la rafale (ligne `[FIGHT] End fight` à moins de
    /// [`FIGHT_END_WINDOW_MS`]) ; `None` pour une réussite hors combat (PNJ…).
    pub fight: Option<i64>,
    /// Les personnages du roster de CE combat (titulaire et héros) — vide hors combat : seuls
    /// les personnages connectés sont alors candidats, l'interface les connaît.
    pub played: Vec<String>,
    /// Lue pendant le rattrapage initial du fichier : déjà vécue, le joueur n'a pas à trancher.
    pub initial: bool,
}

#[derive(Debug, Clone)]
struct OpenBurst {
    quest_id: i64,
    first_line_ms: Option<i64>,
    at_ms: i64,
    count: u32,
}

/// Regroupe les lignes de réussite en rafales.
#[derive(Debug, Default)]
pub struct BurstCollector {
    open: Option<OpenBurst>,
}

impl BurstCollector {
    /// Ajoute une ligne ; rend la rafale précédente si celle-ci n'en fait pas partie.
    pub fn push(&mut self, line: AchievementLine, now_ms: i64) -> Option<(i64, i64, u32)> {
        if let Some(open) = &mut self.open {
            let close_enough = match (open.first_line_ms, line.line_ms) {
                (Some(first), Some(this)) => (this - first).abs() <= BURST_WINDOW_MS,
                _ => true,
            };
            if open.quest_id == line.quest_id && close_enough {
                open.count += 1;
                return None;
            }
        }
        let closed = self.flush();
        self.open = Some(OpenBurst {
            quest_id: line.quest_id,
            first_line_ms: line.line_ms,
            at_ms: line.server_ms.unwrap_or(now_ms),
            count: 1,
        });
        closed
    }

    /// Ferme la rafale en cours : `(quest_id, at_ms, count)`.
    pub fn flush(&mut self) -> Option<(i64, i64, u32)> {
        self.open
            .take()
            .map(|open| (open.quest_id, open.at_ms, open.count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = " INFO 13:26:33,092 [AWT-EventQueue-0] (bfK:356) - ! Achievement unlocked ! : 5259 on Mon Nov 30 14:26:35 CET 2026 (server time)";

    #[test]
    fn lit_une_ligne_reelle() {
        let line = parse_line(LINE).unwrap();
        assert_eq!(line.quest_id, 5259);
        assert_eq!(line.line_ms, Some(((13 * 60 + 26) * 60 + 33) * 1000 + 92));
        // 14:26:35 CET = 13:26:35 UTC.
        assert_eq!(
            line.server_ms,
            Some(utc_ms_from_civil(
                2026,
                11,
                30,
                ((13 * 60 + 26) * 60 + 35) * 1000
            ))
        );
        assert!(parse_line(" INFO 13:26:33,091 [AWT-EventQueue-0] (bfK:320) - Achievement objective completed : 10934").is_none());
    }

    #[test]
    fn l_heure_d_ete_compte_deux_heures() {
        let line = parse_line(" INFO 10:00:00,000 [x] (y) - ! Achievement unlocked ! : 1 on Sun Jul 05 12:00:00 CEST 2026 (server time)").unwrap();
        assert_eq!(
            line.server_ms,
            Some(utc_ms_from_civil(2026, 7, 5, 10 * 3_600_000))
        );
    }

    #[test]
    fn trois_lignes_rapprochees_font_une_rafale() {
        let mut collector = BurstCollector::default();
        let first = parse_line(LINE).unwrap();
        let second = AchievementLine {
            line_ms: first.line_ms.map(|ms| ms + 13),
            ..first
        };
        assert_eq!(collector.push(first, 0), None);
        assert_eq!(collector.push(second, 0), None);
        assert_eq!(collector.push(second, 0), None);
        let other = AchievementLine {
            quest_id: 3874,
            ..first
        };
        let closed = collector.push(other, 0).unwrap();
        assert_eq!((closed.0, closed.2), (5259, 3));
        assert_eq!(collector.flush().map(|b| (b.0, b.2)), Some((3874, 1)));
    }

    #[test]
    fn deux_remises_espacees_font_deux_rafales() {
        let mut collector = BurstCollector::default();
        let first = parse_line(LINE).unwrap();
        let later = AchievementLine {
            line_ms: first.line_ms.map(|ms| ms + 12_000),
            ..first
        };
        assert_eq!(collector.push(first, 0), None);
        assert!(collector.push(later, 0).is_some());
    }

    #[test]
    fn lit_la_fin_d_un_combat() {
        let line =
            " INFO 22:45:02,030 [AWT-EventQueue-0] (aWF:91) - [FIGHT] End fight with id 1552060583";
        assert_eq!(
            parse_fight_end(line),
            Some((1552060583, Some(((22 * 60 + 45) * 60 + 2) * 1000 + 30)))
        );
        assert!(parse_fight_end(" INFO 22:45:02,030 [x] (y) - CREATION DU COMBAT").is_none());
    }
}
