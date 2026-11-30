//! Icônes réelles d'objets/monstres (wakassets, puis le CDN de l'overlay pour ce qui y manque —
//! voir `overlay_engine::IconRef::image_paths` et `overlay_sync::client::icon_urls`) —
//! remplace l'icône générique du panneau Suivi (`panels::watchlist`) dès qu'une entrée est résolue
//! par le catalogue (`CatalogIndex`, voir `catalog.rs`). Retour utilisateur 2026-09-02 : « comme
//! les images de ressources/monstres n'est pas présent c'est très compliqué pour l'utilisateur »
//! de distinguer les tuiles entre elles avec la même icône générique partout.
//!
//! Deux couches distinctes, pour la même raison que `portraits.rs`/`ui_icons.rs` ne sont PAS
//! partagées entre fenêtres (une `egui::TextureHandle` est liée à SON `egui::Context`, jamais
//! transférable à un autre) :
//! - [`RemoteIconStore`] : un thread dédié PARTAGÉ par toutes les fenêtres overlay — télécharge
//!   (best-effort, `overlay_sync::icon_cache` en repli disque) et décode chaque icône UNE SEULE
//!   fois même avec plusieurs comptes/fenêtres, réveille l'UI (`UserEvent::NewSnapshot`,
//!   réutilisé tel quel — toutes les fenêtres redessinent déjà dessus) dès qu'une icône est prête.
//! - [`RemoteIconTextures`] : cache PAR FENÊTRE des `egui::TextureHandle` déjà uploadées depuis
//!   les octets décodés partagés ci-dessus — un upload par fenêtre qui affiche cette icône, mais
//!   jamais un second téléchargement.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

use overlay_engine::{IconKind, IconRef};
use winit::event_loop::EventLoopProxy;

use crate::render_content::UserEvent;

type IconKey = (IconKind, String);

fn key_of(icon: &IconRef) -> IconKey {
    (icon.kind, icon.gfx_id.clone())
}

/// Image décodée en RGBA8, prête à être uploadée comme texture — voir `RemoteIconTextures`.
struct DecodedIcon {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// Nombre de téléchargements simultanés. Quatre : assez pour qu'une liste d'autocomplétion de
/// cent entrées s'illustre en une ou deux secondes plutôt qu'en quinze, assez peu pour ne pas
/// ressembler à une rafale vue du CDN. Le cache disque rend de toute façon les lancements suivants
/// quasi instantanés.
const WORKERS: usize = 4;

/// Une icône en attente de téléchargement, ordonnée pour le tas de `PendingRequests` : la frame
/// la plus récente d'abord, et **dans l'ordre de demande à l'intérieur d'une même frame** — voir
/// `RemoteIconStore`.
struct Pending {
    frame: u64,
    seq: std::cmp::Reverse<u64>,
    icon: IconRef,
}

impl PartialEq for Pending {
    fn eq(&self, other: &Self) -> bool {
        self.frame == other.frame && self.seq == other.seq
    }
}
impl Eq for Pending {}
impl PartialOrd for Pending {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Pending {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.frame, self.seq).cmp(&(other.frame, other.seq))
    }
}

/// File d'attente des icônes à télécharger — **un tas, pas une file** : voir `RemoteIconStore`.
#[derive(Default)]
struct PendingRequests {
    heap: std::collections::BinaryHeap<Pending>,
    /// Numéro d'ordre de la prochaine demande — départage deux demandes d'une même frame.
    seq: u64,
    /// Vrai une fois le dernier `RemoteIconStore` abandonné : les threads s'arrêtent au lieu
    /// d'attendre indéfiniment une requête qui ne viendra plus.
    closed: bool,
}

/// Partagé (via `Clone`, tous les champs sont eux-mêmes des `Arc`) entre toutes les fenêtres
/// overlay — voir la doc de module. `spawn` démarre les threads dédiés une seule fois ; les clones
/// suivants partagent le même état.
///
/// ## La frame la plus récente d'abord, et dans son ordre (2026-09-12)
///
/// Le champ d'autocomplétion demande les icônes de tout ce qu'il affiche, à chaque frappe :
/// « bou », puis « bouf », puis « bouft »… Servies dans l'ordre d'arrivée, les icônes de la requête
/// courante passaient après celles de trois préfixes que l'utilisateur ne regarde déjà plus —
/// c'est ce que l'on voyait : des rangées qui restaient sans image plusieurs secondes après la
/// frappe, alors que le réseau travaillait.
///
/// D'où un tas ordonné par **numéro de frame egui décroissant** (`Context::cumulative_pass_nr`,
/// transmis par `RemoteIconTextures::resolve`) : ce que la dernière frame a demandé part en
/// premier, les préfixes abandonnés suivent, et finissent en cache pour la prochaine fois. Une
/// simple pile LIFO ne suffisait pas — essayée d'abord : elle renversait aussi l'ordre À
/// L'INTÉRIEUR d'une frame, donc servait la centième rangée (jamais visible sans défiler) avant la
/// première. À frame égale, l'ordre de demande est conservé — et l'appelant demande dans l'ordre
/// d'affichage.
#[derive(Clone)]
pub struct RemoteIconStore {
    decoded: Arc<Mutex<HashMap<IconKey, Arc<DecodedIcon>>>>,
    /// Icônes déjà demandées (avec ou sans succès) — jamais redemander une icône dont le
    /// téléchargement a échoué à CE lancement (un CDN externe qui répond une fois en erreur pour
    /// un `gfx_id` donné a peu de chances de mieux répondre à la tentative suivante ; un vrai
    /// mécanisme de retenter serait pertinent mais hors périmètre de cette itération).
    requested: Arc<Mutex<HashSet<IconKey>>>,
    pending: Arc<(Mutex<PendingRequests>, Condvar)>,
}

impl RemoteIconStore {
    pub fn spawn(proxy: EventLoopProxy<UserEvent>) -> Self {
        let decoded: Arc<Mutex<HashMap<IconKey, Arc<DecodedIcon>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let pending: Arc<(Mutex<PendingRequests>, Condvar)> = Arc::default();

        for n in 0..WORKERS {
            let decoded = Arc::clone(&decoded);
            let pending = Arc::clone(&pending);
            let proxy = proxy.clone();
            thread::Builder::new()
                .name(format!("overlay-icons-{n}"))
                .spawn(move || {
                    let (queue, ready) = &*pending;
                    loop {
                        let icon = {
                            let mut guard = queue.lock().unwrap();
                            loop {
                                if let Some(pending) = guard.heap.pop() {
                                    break pending.icon;
                                }
                                if guard.closed {
                                    return;
                                }
                                guard = ready.wait(guard).unwrap();
                            }
                        };
                        let key = key_of(&icon);
                        if let Some(decoded_icon) = fetch_and_decode(&icon) {
                            decoded.lock().unwrap().insert(key, Arc::new(decoded_icon));
                            let _ = proxy.send_event(UserEvent::NewSnapshot);
                        }
                    }
                })
                .expect("échec de création du thread des icônes distantes");
        }

        Self {
            decoded,
            requested: Arc::new(Mutex::new(HashSet::new())),
            pending,
        }
    }

    /// Store vide, SANS thread réseau — pour un harnais de test qui ne doit dépendre d'aucun accès
    /// réseau (§17.1 du plan : « `RemoteIconStore` construit à la main dans le harnais, jamais
    /// alimenté par le thread réseau réel »). `decoded_or_request` y renvoie toujours `None`
    /// (repli sur l'icône générique) : la file est marquée fermée, rien n'y est jamais déposé.
    pub fn empty() -> Self {
        Self {
            decoded: Arc::new(Mutex::new(HashMap::new())),
            requested: Arc::new(Mutex::new(HashSet::new())),
            pending: Arc::new((
                Mutex::new(PendingRequests {
                    closed: true,
                    ..Default::default()
                }),
                Condvar::new(),
            )),
        }
    }

    /// Injecte une icône déjà disponible sous forme de fichier PNG/WebP — pour un harnais de rendu
    /// (`overlay-testkit`) qui doit montrer de VRAIES icônes sans jamais toucher le réseau
    /// (§17.1 du plan : « construit à la main dans le harnais, jamais alimenté par le thread
    /// réseau réel »), à partir de fixtures versionnées. Même décodage que le thread réseau
    /// (`fetch_and_decode`), même table `decoded` : l'UI ne fait aucune différence. Renvoie
    /// `false` (et n'insère rien) si `bytes` n'est pas une image lisible. Jamais appelé par le code
    /// de production — mais pas `#[cfg(test)]` : les tests d'intégration d'un AUTRE crate ne
    /// compilent pas la lib en `cfg(test)`.
    pub fn preload(&self, icon: &IconRef, bytes: &[u8]) -> bool {
        let Some(decoded) = decode_icon(bytes, icon.kind) else {
            return false;
        };
        let key = key_of(icon);
        self.requested.lock().unwrap().insert(key.clone());
        self.decoded.lock().unwrap().insert(key, Arc::new(decoded));
        true
    }

    /// Octets décodés déjà disponibles pour cette icône ; sinon programme son téléchargement (une
    /// seule fois par icône, voir `requested`) et renvoie `None` pour ce rendu — l'appelant garde
    /// son repli générique jusqu'au prochain redessin (déclenché par un thread ci-dessus une fois
    /// l'icône prête).
    fn decoded_or_request(&self, icon: &IconRef, frame: u64) -> Option<Arc<DecodedIcon>> {
        let key = key_of(icon);
        if let Some(decoded) = self.decoded.lock().unwrap().get(&key) {
            return Some(Arc::clone(decoded));
        }
        if self.requested.lock().unwrap().insert(key) {
            let (queue, ready) = &*self.pending;
            let mut guard = queue.lock().unwrap();
            if !guard.closed {
                let seq = guard.seq;
                guard.seq += 1;
                guard.heap.push(Pending {
                    frame,
                    seq: std::cmp::Reverse(seq),
                    icon: icon.clone(),
                });
                ready.notify_one();
            }
        }
        None
    }
}

impl Drop for RemoteIconStore {
    fn drop(&mut self) {
        // Le dernier clone parti, plus personne ne peut déposer : les threads peuvent s'arrêter.
        if Arc::strong_count(&self.pending) == 1 {
            let (queue, ready) = &*self.pending;
            queue.lock().unwrap().closed = true;
            ready.notify_all();
        }
    }
}

/// Télécharge les octets d'une icône en essayant ses sources **dans l'ordre**
/// (`IconRef::image_paths` sur wakassets, puis sur le CDN de l'overlay —
/// `overlay_sync::client::icon_urls`) : la première qui répond gagne, les échecs intermédiaires ne
/// sont que
/// tracés en `debug` (un monstre absent de `monsters/` mais présent dans `monsterIllustrations/`
/// est un cas normal, pas une anomalie), seul l'échec de TOUTES les sources vaut un `warn`. Mise en
/// cache sous la clé de l'icône (`kind`, `gfx_id`), quelle que soit la source gagnante : le cache
/// disque ne connaît que l'icône, pas l'URL qui l'a servie, et un `gfx_id` ne vit jamais dans les
/// deux dossiers à la fois.
fn fetch_bytes_from_any_source(icon: &IconRef) -> Option<Vec<u8>> {
    let urls = overlay_sync::client::icon_urls(&icon.image_paths());
    for url in &urls {
        match overlay_sync::client::fetch_public_bytes(url) {
            Ok(bytes) => return Some(bytes),
            Err(err) => tracing::debug!(%url, %err, "source d'icône distante sans réponse"),
        }
    }
    tracing::warn!(
        sources = ?urls,
        "icône distante injoignable sur toutes ses sources, repli sur l'icône générique"
    );
    None
}

fn fetch_and_decode(icon: &IconRef) -> Option<DecodedIcon> {
    let bytes = overlay_sync::icon_cache::load(icon.kind, &icon.gfx_id).or_else(|| {
        let fetched = fetch_bytes_from_any_source(icon)?;
        overlay_sync::icon_cache::save(icon.kind, &icon.gfx_id, &fetched);
        Some(fetched)
    })?;

    let decoded = decode_icon(&bytes, icon.kind);
    if decoded.is_none() {
        tracing::warn!(path = %icon.image_path(), "icône distante récupérée mais illisible");
    }
    decoded
}

/// Décode un fichier image (PNG/WebP, voir les features de `image` dans `Cargo.toml`) en RGBA8 —
/// partagé entre le thread réseau (`fetch_and_decode`) et l'injection de fixtures
/// (`RemoteIconStore::preload`).
fn decode_icon(bytes: &[u8], kind: IconKind) -> Option<DecodedIcon> {
    let image = image::load_from_memory(bytes).ok()?;
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    let mut rgba = rgba.into_raw();
    if kind == IconKind::BossIllustration {
        strip_white_outline(&mut rgba, width, height);
    }
    Some(DecodedIcon {
        width,
        height,
        rgba,
    })
}

/// Épaisseur (px) du liseré blanc des illustrations de donjon — voir [`strip_white_outline`].
const OUTLINE_WIDTH: u8 = 4;

/// **Liseré blanc des illustrations de donjon** (2026-11-28, retour utilisateur) : les
/// `bossIllustrations` de wakassets (391 × 194) sont détourées d'un trait blanc opaque de deux à
/// trois pixels, pensé pour la taille d'origine. Réduites cinq fois dans la fenêtre d'historique,
/// il devenait un pointillé blanc crénelé autour des portes. Les pixels clairs à moins de
/// [`OUTLINE_WIDTH`] px du transparent (voisinage de huit) deviennent transparents : le liseré
/// disparaît, l'image garde sa silhouette (à cette échelle, quatre pixels d'un pelage blanc en
/// bordure pèsent moins d'un pixel affiché).
fn strip_white_outline(rgba: &mut [u8], width: u32, height: u32) {
    let (w, h) = (width as usize, height as usize);
    let mut distance = vec![u8::MAX; w * h];
    let mut queue = std::collections::VecDeque::new();
    for (index, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
        if pixel[3] < 8 {
            distance[index] = 0;
            queue.push_back(index);
        }
    }
    while let Some(index) = queue.pop_front() {
        let d = distance[index];
        if d >= OUTLINE_WIDTH {
            continue;
        }
        let (x, y) = (index % w, index / w);
        for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                let next = ny * w + nx;
                if distance[next] == u8::MAX {
                    distance[next] = d + 1;
                    queue.push_back(next);
                }
            }
        }
    }
    for (pixel, d) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(distance) {
        if d != 0 && d != u8::MAX && pixel[0].min(pixel[1]).min(pixel[2]) > 170 {
            pixel[3] = 0;
        }
    }
}

/// Taille, en pixels, à laquelle réduire une image de `size` px pour l'afficher contenue dans
/// `target` px — `None` quand elle est déjà assez proche (ou plus petite) pour que le GPU s'en
/// charge sans créneler.
///
/// **Taille exacte, en une passe** (2026-11-30) : jusque-là l'image était réduite par moitiés
/// (`2^n`), puis le GPU — bilinéaire, sans mipmaps chez egui-wgpu — finissait d'un facteur
/// inférieur à deux, ce qui laissait encore un léger crénelage. Réduite directement à la taille
/// où elle est peinte, elle n'est plus du tout rééchantillonnée par le GPU.
pub(crate) fn fit_size(size: [u32; 2], target: egui::Vec2) -> Option<[u32; 2]> {
    if target.x <= 0.0 || target.y <= 0.0 || size[0] == 0 || size[1] == 0 {
        return None;
    }
    let scale = (target.x / size[0] as f32).min(target.y / size[1] as f32);
    // Moins de 15 % de réduction : l'échantillonnage bilinéaire reste propre.
    if scale > 0.87 {
        return None;
    }
    Some([
        ((size[0] as f32 * scale).round() as u32).max(1),
        ((size[1] as f32 * scale).round() as u32).max(1),
    ])
}

/// `rgba` (non prémultiplié, `width` × `height`) réduit à `to`, filtré (Lanczos) en alpha
/// prémultiplié — sans quoi les pixels transparents déteindraient en halo sur les bords.
/// Partagé avec les portraits de classe (`crate::portraits`).
pub(crate) fn resize_premultiplied(
    rgba: &[u8],
    width: u32,
    height: u32,
    to: [u32; 2],
) -> egui::ColorImage {
    let [w, h] = to;
    let mut source = image::Rgba32FImage::new(width, height);
    for (pixel, rgba) in source.pixels_mut().zip(rgba.as_chunks::<4>().0) {
        let alpha = f32::from(rgba[3]) / 255.0;
        let channel = |c: u8| f32::from(c) / 255.0 * alpha;
        *pixel = image::Rgba([channel(rgba[0]), channel(rgba[1]), channel(rgba[2]), alpha]);
    }
    let small = image::imageops::resize(&source, w, h, image::imageops::FilterType::Lanczos3);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for pixel in small.pixels() {
        let alpha = pixel[3].clamp(0.0, 1.0);
        let byte = |v: f32| (v.clamp(0.0, alpha) * 255.0 + 0.5) as u8;
        out.extend([byte(pixel[0]), byte(pixel[1]), byte(pixel[2]), byte(alpha)]);
    }
    egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &out)
}

fn downscaled(decoded: &DecodedIcon, to: [u32; 2]) -> egui::ColorImage {
    resize_premultiplied(&decoded.rgba, decoded.width, decoded.height, to)
}

/// Cache PAR FENÊTRE des textures déjà uploadées — voir la doc de module. Un champ de plus sur
/// `OverlayWindow`, comme `portraits`/`icons`.
#[derive(Default)]
pub struct RemoteIconTextures {
    uploaded: HashMap<IconKey, egui::TextureHandle>,
    /// Les versions réduites, par taille en pixels — voir [`Self::resolve_fit`].
    reduced: HashMap<(IconKey, [u32; 2]), egui::TextureHandle>,
}

impl RemoteIconTextures {
    /// Texture prête à afficher pour cette icône — `None` tant qu'elle n'a pas fini de
    /// télécharger/décoder (l'appelant garde son repli générique dans ce cas, voir
    /// `panels::watchlist::entry_tile`). Ne fait JAMAIS d'appel réseau elle-même : uploade
    /// seulement des octets déjà décodés par `RemoteIconStore`, sur le thread appelant (thread de
    /// rendu) — l'upload GPU d'une petite icône est négligeable, contrairement au téléchargement.
    pub fn resolve(
        &mut self,
        ctx: &egui::Context,
        store: &RemoteIconStore,
        icon: &IconRef,
    ) -> Option<egui::TextureHandle> {
        let key = key_of(icon);
        if let Some(handle) = self.uploaded.get(&key) {
            return Some(handle.clone());
        }
        let decoded = store.decoded_or_request(icon, ctx.cumulative_pass_nr())?;
        let color_image = egui::ColorImage::from_rgba_unmultiplied(
            [decoded.width as usize, decoded.height as usize],
            &decoded.rgba,
        );
        let handle = ctx.load_texture(
            format!("remote-icon-{:?}-{}", icon.kind, icon.gfx_id),
            color_image,
            egui::TextureOptions::LINEAR,
        );
        self.uploaded.insert(key, handle.clone());
        Some(handle)
    }

    /// Comme [`Self::resolve`], pour une image affichée **bien plus petite** que sa taille
    /// d'origine dans `target` (pixels physiques, image contenue) : une version réduite sur le
    /// CPU, filtrée — le GPU, sans mipmaps, la crénelait (2026-11-28 : illustrations de donjon de
    /// 391 px affichées en 72, icônes de monstre de 200 px en 36).
    pub fn resolve_fit(
        &mut self,
        ctx: &egui::Context,
        store: &RemoteIconStore,
        icon: &IconRef,
        target: egui::Vec2,
    ) -> Option<egui::TextureHandle> {
        let key = key_of(icon);
        let decoded = store.decoded_or_request(icon, ctx.cumulative_pass_nr())?;
        let Some(size) = fit_size([decoded.width, decoded.height], target) else {
            return self.resolve(ctx, store, icon);
        };
        if let Some(handle) = self.reduced.get(&(key.clone(), size)) {
            return Some(handle.clone());
        }
        let handle = ctx.load_texture(
            format!(
                "remote-icon-{:?}-{}-{}x{}",
                icon.kind, icon.gfx_id, size[0], size[1]
            ),
            downscaled(&decoded, size),
            egui::TextureOptions::LINEAR,
        );
        self.reduced.insert((key, size), handle.clone());
        Some(handle)
    }
}

#[cfg(test)]
mod quality_tests {
    use super::*;

    #[test]
    fn taille_de_reduction() {
        // Réduite à la taille exacte où elle est peinte, proportions gardées.
        assert_eq!(fit_size([391, 194], egui::vec2(72.0, 36.0)), Some([72, 36]));
        assert_eq!(fit_size([200, 200], egui::vec2(28.0, 28.0)), Some([28, 28]));
        assert_eq!(fit_size([48, 48], egui::vec2(28.0, 28.0)), Some([28, 28]));
        // Déjà à sa taille, plus petite, ou presque : le GPU s'en charge.
        assert_eq!(fit_size([32, 32], egui::vec2(36.0, 36.0)), None);
        assert_eq!(fit_size([30, 30], egui::vec2(28.0, 28.0)), None);
        assert_eq!(fit_size([391, 194], egui::vec2(400.0, 200.0)), None);
    }

    /// Le trait blanc du bord part, le blanc au cœur de l'image reste.
    #[test]
    fn liseré_blanc_retiré() {
        // 12 × 1 : transparent, deux blancs (liseré), deux sombres, quatre blancs loin du bord.
        let mut row = Vec::new();
        for px in [
            [0, 0, 0, 0],
            [255, 255, 255, 255],
            [250, 250, 250, 200],
            [40, 30, 20, 255],
            [40, 30, 20, 255],
            [40, 30, 20, 255],
            [40, 30, 20, 255],
            [255, 255, 255, 255],
            [255, 255, 255, 255],
            [255, 255, 255, 255],
            [255, 255, 255, 255],
            [40, 30, 20, 255],
        ] {
            row.extend(px);
        }
        strip_white_outline(&mut row, 12, 1);
        let alpha: Vec<u8> = row.chunks_exact(4).map(|p| p[3]).collect();
        assert_eq!(
            alpha,
            [0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255]
        );
    }

    #[test]
    fn reduction_sans_halo() {
        // Un carré opaque rouge sur fond transparent blanc : réduit, aucun pixel ne blanchit.
        let mut rgba = Vec::new();
        for y in 0..8 {
            for x in 0..8 {
                let inside = (2..6).contains(&x) && (2..6).contains(&y);
                rgba.extend(if inside {
                    [200, 0, 0, 255]
                } else {
                    [255, 255, 255, 0]
                });
            }
        }
        let image = downscaled(
            &DecodedIcon {
                width: 8,
                height: 8,
                rgba,
            },
            [4, 4],
        );
        assert_eq!(image.size, [4, 4]);
        for pixel in &image.pixels {
            assert!(pixel.g() <= pixel.r() / 4 + 2, "halo : {pixel:?}");
        }
    }
}
