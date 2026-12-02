//! **Atlas unique du design system** — toutes les textures du manifeste (`DsTexture`) et tous les
//! glyphes (`DsIcon`) réunis dans UNE seule image, téléversée UNE fois sur le GPU pour tout le
//! processus.
//!
//! Motivation (mesure du 2026-12-02, overlay attaché à deux jeux : ~1 Go privé) : chaque fenêtre
//! overlay a son propre `egui::Context`, et `DesignSystem::get` y téléversait ses 118 textures —
//! autant de copies GPU que de fenêtres, plus une texture, un sampler et un bind group par image
//! et par fenêtre. Avec l'atlas, les fenêtres partagent la même texture wgpu
//! (`frame::design_atlas_view`) et n'enregistrent chacune qu'UNE poignée egui
//! (`Renderer::register_native_texture`).
//!
//! Disposition : empaquetage par étagères (images triées par hauteur décroissante), chaque image
//! entourée de [`PAD`] pixels qui **répètent son bord** (extrusion). Un échantillonnage linéaire au
//! bord d'une image lit donc ses propres pixels, jamais ceux de la voisine : le rendu est celui
//! d'une texture isolée en `ClampToEdge`, ce qu'était chaque texture avant l'atlas.

use std::sync::OnceLock;

use super::{DsIcon, DsTexture};

/// Largeur cible de l'atlas. 2048 est aussi le `max_texture_side` par défaut d'egui : le repli
/// `ctx.load_texture` (harnais de rendu, sans GPU partagé) l'accepte sans redimensionner.
const ATLAS_WIDTH: usize = 2048;

/// Bordure extrudée autour de chaque image, en pixels.
const PAD: usize = 2;

/// Rectangle d'une image dans l'atlas, en pixels (sans la bordure).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// Disposition calculée une fois pour tout le processus.
#[derive(Debug)]
pub struct Layout {
    pub size: [usize; 2],
    /// Indexé comme [`sources`] : d'abord les `DsTexture`, puis les `DsIcon`.
    pub slots: Vec<Slot>,
}

/// Octets PNG de chaque image, dans l'ordre de l'atlas : `DsTexture::ALL` puis `DsIcon::ALL`.
fn sources() -> impl Iterator<Item = &'static [u8]> {
    DsTexture::ALL
        .iter()
        .map(|t| t.spec().bytes)
        .chain(DsIcon::ALL.iter().map(|i| i.spec().bytes))
}

/// Index d'une texture dans l'atlas.
pub fn texture_slot(texture: DsTexture) -> usize {
    texture.index()
}

/// Index d'un glyphe dans l'atlas.
pub fn icon_slot(icon: DsIcon) -> usize {
    DsTexture::ALL.len() + icon.index()
}

/// Dimensions lues dans l'en-tête PNG, sans décoder les pixels.
fn dimensions(bytes: &[u8]) -> (usize, usize) {
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .expect("en-tête d'asset illisible")
        .into_dimensions()
        .expect("texture du design system invalide — asset corrompu au build");
    (w as usize, h as usize)
}

/// Empaquetage par étagères. Pure : testable sans asset.
fn pack(sizes: &[(usize, usize)]) -> Layout {
    let widest = sizes.iter().map(|&(w, _)| w + 2 * PAD).max().unwrap_or(0);
    let width = ATLAS_WIDTH.max(widest);
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sizes[i].1));

    let mut slots = vec![
        Slot {
            x: 0,
            y: 0,
            w: 0,
            h: 0
        };
        sizes.len()
    ];
    let (mut x, mut y, mut shelf_h) = (0usize, 0usize, 0usize);
    for i in order {
        let (w, h) = sizes[i];
        let (cell_w, cell_h) = (w + 2 * PAD, h + 2 * PAD);
        if x + cell_w > width {
            y += shelf_h;
            x = 0;
            shelf_h = 0;
        }
        slots[i] = Slot {
            x: x + PAD,
            y: y + PAD,
            w,
            h,
        };
        x += cell_w;
        shelf_h = shelf_h.max(cell_h);
    }
    Layout {
        size: [width, y + shelf_h],
        slots,
    }
}

/// La disposition de l'atlas, calculée au premier appel (en-têtes PNG seulement).
pub fn layout() -> &'static Layout {
    static LAYOUT: OnceLock<Layout> = OnceLock::new();
    LAYOUT.get_or_init(|| {
        let sizes: Vec<_> = sources().map(dimensions).collect();
        let layout = pack(&sizes);
        tracing::debug!(
            largeur = layout.size[0],
            hauteur = layout.size[1],
            images = sizes.len(),
            "atlas du design system disposé"
        );
        layout
    })
}

/// Décode toutes les images et compose l'atlas (Color32 prémultiplié, comme
/// `ColorImage::from_rgba_unmultiplied`). L'appelant le téléverse puis le libère : rien ne reste
/// en mémoire CPU.
pub fn build_image() -> egui::ColorImage {
    let layout = layout();
    let [width, height] = layout.size;
    let mut atlas = egui::ColorImage::filled([width, height], egui::Color32::TRANSPARENT);
    for (bytes, slot) in sources().zip(&layout.slots) {
        let decoded = image::load_from_memory(bytes)
            .expect("texture du design system invalide — asset corrompu au build")
            .to_rgba8();
        let image = egui::ColorImage::from_rgba_unmultiplied([slot.w, slot.h], decoded.as_raw());
        blit_extruded(&mut atlas, &image, slot);
    }
    atlas
}

/// Copie `image` à `slot`, puis répète ses bords sur [`PAD`] pixels autour.
fn blit_extruded(atlas: &mut egui::ColorImage, image: &egui::ColorImage, slot: &Slot) {
    let atlas_w = atlas.size[0];
    let (w, h) = (slot.w as isize, slot.h as isize);
    let pad = PAD as isize;
    for dy in -pad..h + pad {
        let sy = dy.clamp(0, h - 1) as usize;
        let ty = (slot.y as isize + dy) as usize;
        for dx in -pad..w + pad {
            let sx = dx.clamp(0, w - 1) as usize;
            let tx = (slot.x as isize + dx) as usize;
            atlas.pixels[ty * atlas_w + tx] = image.pixels[sy * slot.w + sx];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_ne_chevauche_rien() {
        let sizes = [(100, 50), (2000, 10), (30, 300), (64, 64), (1, 1)];
        let layout = pack(&sizes);
        let cells: Vec<_> = layout
            .slots
            .iter()
            .map(|s| (s.x - PAD, s.y - PAD, s.w + 2 * PAD, s.h + 2 * PAD))
            .collect();
        for (i, a) in cells.iter().enumerate() {
            assert!(a.0 + a.2 <= layout.size[0] && a.1 + a.3 <= layout.size[1]);
            for b in &cells[i + 1..] {
                let disjoint =
                    a.0 + a.2 <= b.0 || b.0 + b.2 <= a.0 || a.1 + a.3 <= b.1 || b.1 + b.3 <= a.1;
                assert!(disjoint, "{a:?} chevauche {b:?}");
            }
        }
    }

    /// Garde-fou mémoire : l'atlas réel tient dans 2048 × 2048 (16 Mo RGBA au plus).
    #[test]
    fn atlas_reel_tient_dans_2048() {
        let layout = layout();
        assert_eq!(
            layout.size[0], ATLAS_WIDTH,
            "une image dépasse la largeur de l'atlas"
        );
        assert!(
            layout.size[1] <= 2048,
            "atlas trop haut : {:?}",
            layout.size
        );
    }

    #[test]
    fn extrusion_repete_le_bord() {
        let mut atlas = egui::ColorImage::filled([8, 8], egui::Color32::TRANSPARENT);
        let image = egui::ColorImage::filled([2, 2], egui::Color32::RED);
        blit_extruded(
            &mut atlas,
            &image,
            &Slot {
                x: 2,
                y: 2,
                w: 2,
                h: 2,
            },
        );
        assert_eq!(atlas.pixels[0], egui::Color32::RED);
        assert_eq!(atlas.pixels[5 * 8 + 5], egui::Color32::RED);
        assert_eq!(atlas.pixels[6 * 8 + 6], egui::Color32::TRANSPARENT);
    }
}
