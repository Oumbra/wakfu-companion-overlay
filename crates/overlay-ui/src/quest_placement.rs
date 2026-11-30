//! **Où poser le panneau des quêtes dans le jeu** (2026-11-30) — partagé par les deux hôtes.
//!
//! Même vocabulaire et même bornage que la bande Récap (`recap_placement`) : un décalage depuis
//! le coin haut-gauche de la zone cliente, borné pour que le bloc reste dans le cadre, et `None`
//! tant que le joueur ne l'a pas déplacé. Seul l'ancrage d'origine diffère : **en haut à droite**,
//! sous la barre du client, là où le jeu n'affiche rien en exploration.

use crate::recap_placement::{clamp, Band, ClientArea};

/// Marge au bord droit et au bord haut de la zone cliente, en pixels physiques.
pub const DEFAULT_MARGIN: (i32, i32) = (12, 112);

/// Aimantation au retour près de l'ancrage d'origine — même rayon que la bande Récap.
pub const SNAP_RADIUS_PX: i32 = crate::recap_placement::SNAP_RADIUS_PX;

/// La fenêtre du panneau, en pixels physiques : `reserve` est la hauteur des onglets au-dessus
/// du bloc (`panels::quest_overlay::TAB_RESERVE` à l'échelle de l'écran).
pub fn band(width: i32, height: i32, scale: f64) -> Band {
    Band {
        width,
        height,
        reserve: (crate::panels::quest_overlay::TAB_RESERVE as f64 * scale).round() as i32,
        actions: 0,
    }
}

/// Le décalage d'origine pour cette zone cliente.
pub fn default_offset(client: ClientArea, band: Band) -> (i32, i32) {
    (
        client.width - band.width - DEFAULT_MARGIN.0,
        DEFAULT_MARGIN.1,
    )
}

/// Position de la fenêtre OS pour un décalage (`None` : l'ancrage d'origine).
pub fn window_position(offset: Option<(i32, i32)>, client: ClientArea, band: Band) -> (i32, i32) {
    let (x, y) = clamp(offset.unwrap_or(default_offset(client, band)), client, band);
    (client.left + x, client.top + y - band.reserve)
}

/// Le décalage que vaut une position de fenêtre OS (l'inverse de [`window_position`]).
pub fn offset_of(window: (i32, i32), client: ClientArea, band: Band) -> (i32, i32) {
    clamp(
        (window.0 - client.left, window.1 - client.top + band.reserve),
        client,
        band,
    )
}

/// Le décalage d'un glissement : curseur d'écran moins le point de saisie (voir
/// `recap_placement::drag_offset`, qui explique pourquoi on part du curseur d'écran).
pub fn drag_offset(
    cursor: (i32, i32),
    grab: (i32, i32),
    client: ClientArea,
    band: Band,
) -> (i32, i32) {
    offset_of((cursor.0 - grab.0, cursor.1 - grab.1), client, band)
}

/// `None` quand le bloc est reposé près de son ancrage d'origine.
pub fn snap(offset: (i32, i32), client: ClientArea, band: Band) -> Option<(i32, i32)> {
    let origin = default_offset(client, band);
    let (dx, dy) = ((offset.0 - origin.0).abs(), (offset.1 - origin.1).abs());
    (dx > SNAP_RADIUS_PX || dy > SNAP_RADIUS_PX).then_some(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENT: ClientArea = ClientArea {
        left: 100,
        top: 50,
        width: 1600,
        height: 900,
    };

    #[test]
    fn l_ancrage_d_origine_est_en_haut_a_droite() {
        let band = band(480, 120, 1.0);
        let (x, y) = window_position(None, CLIENT, band);
        assert_eq!(x, 100 + 1600 - 480 - 12);
        assert_eq!(y, 50 + 112 - 20);
        assert_eq!(
            offset_of((x, y), CLIENT, band),
            default_offset(CLIENT, band)
        );
    }

    #[test]
    fn reposer_pres_de_l_origine_l_oublie() {
        let band = band(480, 120, 1.0);
        let origin = default_offset(CLIENT, band);
        assert_eq!(snap((origin.0 + 5, origin.1 - 5), CLIENT, band), None);
        assert!(snap((10, 300), CLIENT, band).is_some());
    }
}
