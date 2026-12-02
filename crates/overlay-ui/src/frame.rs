//! État GPU par fenêtre et boucle de peinture par frame — voir la doc de `lib.rs` pour pourquoi ce
//! module (contrairement à `alert_sound`/`game_window`/`engine_thread`) est partagé entre les DEUX
//! binaires (`main.rs` Windows, `bin/wakfu-companion-overlay-x11.rs` Linux) : rien ici ne dépend de
//! l'OS, la seule partie qui en dépendrait (le choix du backend GPU, `init_gpu`) reste
//! volontairement dupliquée dans chaque binaire plutôt que d'être artificiellement partagée ici.

use egui_wgpu::wgpu;

use crate::render_content::{build_ui, RenderContent, RenderOutcome};

/// Instance, adaptateur, device et queue wgpu UNIQUES du processus, partagés par toutes ses
/// fenêtres (les types wgpu sont des poignées clonables vers le même objet).
///
/// Avant 2026-12-02, chaque fenêtre créait les siens : un device DX12 coûte ~80–100 Mo privés
/// (tas de descripteurs, allocateurs, contexte pilote), et un overlay attaché à deux jeux compte
/// une dizaine de fenêtres (cinq panneaux par jeu, plus les Options) — près d'1 Go mesuré par
/// l'utilisateur pour un budget de 300 Mo (`docs/plan-architecture.md` §8). Seuls la `Surface`,
/// le contexte egui et le `Renderer` restent propres à chaque fenêtre.
#[derive(Clone)]
pub struct GpuShared {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

/// Le GPU partagé et l'atlas du design system qui vit dessus.
struct SharedSlot {
    gpu: GpuShared,
    atlas: Option<wgpu::TextureView>,
}

/// **Libérable, pas un `OnceLock`.** Hors jeu, l'overlay n'a plus aucune fenêtre : la Carte de
/// démarrage se ferme dès les chargements faits, les panneaux n'existent que tant qu'un client
/// Wakfu est ouvert. Un `OnceLock` gardait pourtant device et atlas jusqu'à la fin du processus :
/// ~300 Mo en veille au lieu de ~35 Mo (relevé de l'utilisateur, 2026-12-02 — avant le partage,
/// chaque fenêtre emportait son device en se fermant). [`release_shared_gpu`] le vide quand la
/// dernière fenêtre disparaît ; la suivante en recrée un.
static SHARED_GPU: std::sync::Mutex<Option<SharedSlot>> = std::sync::Mutex::new(None);

fn slot() -> std::sync::MutexGuard<'static, Option<SharedSlot>> {
    SHARED_GPU
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Le GPU partagé du processus, s'il existe (créé par la première fenêtre, pas encore libéré).
pub fn shared_gpu() -> Option<GpuShared> {
    slot().as_ref().map(|slot| slot.gpu.clone())
}

/// Enregistre le GPU partagé créé par la première fenêtre. Si un autre est déjà enregistré
/// (impossible tant que les fenêtres naissent sur le seul thread de la boucle winit), c'est le
/// premier qui reste.
pub fn set_shared_gpu(shared: GpuShared) -> GpuShared {
    slot()
        .get_or_insert(SharedSlot {
            gpu: shared,
            atlas: None,
        })
        .gpu
        .clone()
}

/// Libère le GPU partagé et l'atlas : à appeler quand le processus n'a plus aucune fenêtre (mode
/// veille). Le device n'est réellement détruit qu'avec son dernier clone, celui des `GpuState`.
/// Renvoie `true` s'il y avait quelque chose à libérer.
pub fn release_shared_gpu() -> bool {
    slot().take().is_some()
}

/// L'atlas du design system (`design::atlas`) sur le GPU partagé, téléversé au premier appel puis
/// réutilisé par toutes les fenêtres : chacune l'enregistre auprès de son `Renderer`
/// (`register_native_texture`) puis appelle `DesignSystem::install`. L'image CPU composée pour le
/// téléversement est libérée aussitôt. Libéré avec le GPU partagé ([`release_shared_gpu`]).
pub fn design_atlas_view(shared: &GpuShared) -> wgpu::TextureView {
    let mut guard = slot();
    if let Some(view) = guard.as_ref().and_then(|slot| slot.atlas.clone()) {
        return view;
    }
    let view = upload_design_atlas(shared);
    if let Some(slot) = guard.as_mut() {
        slot.atlas = Some(view.clone());
    }
    view
}

fn upload_design_atlas(shared: &GpuShared) -> wgpu::TextureView {
    let image = crate::design::atlas::build_image();
    let [w, h] = image.size.map(|v| v as u32);
    let size = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
    let texture = shared.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("design-atlas"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    shared.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        image.as_raw(),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * w),
            rows_per_image: Some(h),
        },
        size,
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// État GPU/egui d'UNE fenêtre overlay (voir la doc d'`OverlayWindow` dans chaque binaire).
/// `instance`, `device` et `queue` sont des clones du [`GpuShared`] du processus ; la surface,
/// le contexte egui et le renderer sont propres à la fenêtre.
pub struct GpuState {
    /// Conservée (pas seulement une variable locale d'`init_gpu`) pour permettre de RECRÉER
    /// `surface` plus tard — voir `recreate_surface` et sa doc : un simple `surface.configure()`
    /// répété sur la MÊME `Surface` ne suffit pas à rejouer `IDCompositionVisual::SetContent` +
    /// `IDCompositionDevice::Commit()` (chemin `ResizeBuffers` de wgpu-hal, qui les saute
    /// délibérément — voir `vendor/wgpu-hal-30.0.1/src/dx12/mod.rs`), seule une `Surface`
    /// fraîchement créée le fait.
    pub instance: wgpu::Instance,
    pub surface: wgpu::Surface<'static>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub config: wgpu::SurfaceConfiguration,
    pub egui_ctx: egui::Context,
    pub egui_winit: egui_winit::State,
    pub egui_renderer: egui_wgpu::Renderer,
    /// Instant d'ENTRÉE dans l'état `Occluded`/`Timeout` (voir `render`), `None` tant que la
    /// dernière tentative a réussi — sert uniquement à journaliser en `info!` l'ENTRÉE et la SORTIE
    /// de cet état (une fois chacune, jamais à chaque essai de 150 ms) : diagnostic 2026-09-06
    /// (retour utilisateur, instabilité perçue entre les deux overlays malgré le correctif de
    /// boucle de réessai) — sans cette trace, impossible de savoir depuis un simple journal si
    /// l'occlusion se produit effectivement pendant un test donné, combien de temps elle dure, et
    /// si elle coïncide avec les bascules topmost (`main.rs::sync_topmost`) plutôt que de devoir
    /// ré-analyser une vidéo image par image à chaque fois.
    pub occluded_since: Option<std::time::Instant>,
    /// La région cliquable de la dernière frame rendue (voir `crate::hit_region`) — lue par
    /// l'hôte à chaque tick pour décider de `set_cursor_hittest`.
    pub hit_region: crate::hit_region::HitRegion,
    /// Dernier état passé à `Window::set_cursor_hittest` par [`sync_hit_test`] — `None` tant
    /// qu'il ne l'a jamais réglé (la création l'a fait, avec sa propre valeur).
    pub hit_test: Option<bool>,
    /// Événements egui ajoutés à l'entrée de la prochaine frame — le robot de l'essai automatique
    /// (`crate::autotest`) : clics et texte sans la souris ni le clavier du système.
    pub injected_events: Vec<egui::Event>,
    /// Capture demandée pour la prochaine frame (`crate::autotest`) : PNG écrit à ce chemin,
    /// relu sur le GPU — rien n'est lu à l'écran.
    pub capture_to: Option<std::path::PathBuf>,
}

/// Fenêtrage/GPU autour de `render_content::build_ui` (voir sa doc) : prend l'entrée egui de la
/// fenêtre réelle, construit l'interface, puis tessèle/uploade/présente sur la vraie
/// `wgpu::Surface`. Renvoie le délai de redessin demandé par egui pour CETTE fenêtre
/// (`ViewportOutput::repaint_delay`, ex. le délai d'apparition d'une tooltip) — voir le champ
/// `next_redraw_at` de chaque binaire pour pourquoi l'appelant doit impérativement en tenir
/// compte, cette architecture n'ayant pas de boucle de rendu continue — ainsi que le
/// [`RenderOutcome`] produit par cette frame (fermeture du toast, ouverture/action de la modale
/// Options — voir sa doc et celle de `build_ui`).
pub fn render(
    gpu: &mut GpuState,
    window: &winit::window::Window,
    event_loop: &winit::event_loop::ActiveEventLoop,
    content: RenderContent<'_>,
) -> (std::time::Duration, RenderOutcome) {
    // Copiés hors de `content` (tous deux `Copy`) AVANT qu'il ne soit déplacé dans `build_ui` —
    // réutilisés juste en dessous pour le calcul du délai de redessin, sur la MÊME référence de
    // temps que celle vue par le contenu peint (voir la doc de `RenderContent::now`).
    let now = content.now;
    let watchlist_toast = content.watchlist_toast;

    let mut raw_input = gpu.egui_winit.take_egui_input(window);
    raw_input.events.append(&mut gpu.injected_events);
    let (mut full_output, mut outcome) = build_ui(&gpu.egui_ctx, raw_input, content);
    gpu.hit_region = std::mem::take(&mut outcome.hit_region);

    // Repli `Duration::MAX` ("pas de redessin demandé") si jamais le viewport racine n'a pas
    // d'entrée — ne devrait pas arriver en pratique (une seule fenêtre racine par `egui::Context`,
    // jamais de sous-viewport ici).
    let mut repaint_delay = full_output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map_or(std::time::Duration::MAX, |viewport| viewport.repaint_delay);
    // Le toast d'alerte anime des confettis en continu (voir `panels::watchlist::toast_card`) et
    // disparaît de lui-même après `WatchlistToast::hide_at` (voir sa doc) — sans ceci, rien ne
    // redéclencherait de redessin pendant l'animation NI à l'expiration, dans cette architecture
    // sans boucle de rendu continue (§6.1). S'arrête de lui-même dès que `hide_at` est dépassé (le
    // toast n'est alors plus reçu par `panels::watchlist::show`, voir son filtre) — jamais de
    // minuterie à annuler explicitement, seulement des redessins qui cessent d'être redemandés.
    if let Some(toast) = watchlist_toast {
        // Un toast à fermeture manuelle (`hide_at: None`) n'a pas d'échéance à programmer, mais
        // ses confettis tombent quand même : le redessin reste demandé, sans borne de fin.
        if toast.hide_at.is_none_or(|hide_at| hide_at > now) {
            const CONFETTI_FRAME_INTERVAL: std::time::Duration =
                std::time::Duration::from_millis(33); // ~30 images/s, largement suffisant à cette échelle
            repaint_delay = repaint_delay
                .min(
                    toast
                        .hide_at
                        .map_or(std::time::Duration::MAX, |hide_at| hide_at - now),
                )
                .min(CONFETTI_FRAME_INTERVAL);
        }
    }

    // Variante AVEC event loop (plutôt que `handle_platform_output`) : c'est elle qui honore
    // `PlatformOutput::cursor_image` — le curseur du jeu publié par `crate::cursor` — en créant le
    // `winit::window::CustomCursor` correspondant ; sans event loop, egui-winit retombe
    // silencieusement sur le curseur système.
    gpu.egui_winit.handle_platform_output_with_event_loop(
        window,
        event_loop,
        full_output.platform_output,
    );

    let paint_jobs = gpu
        .egui_ctx
        .tessellate(full_output.shapes, full_output.pixels_per_point);

    // Traité inconditionnellement, *avant* toute sortie anticipée ci-dessous : `textures_delta`
    // doit être appliqué (set) puis libéré (free), et explicitement vidé (`clear`) ensuite, quel
    // que soit le sort de cette frame — `TexturesDelta` panique (`debug_assert!`, donc invisible
    // en `--release`, ce qui l'a caché jusqu'ici) si ses collections ne sont pas vides à sa
    // destruction, et les itérer par référence ne les vide pas.
    for (id, deltas) in &full_output.textures_delta.set {
        for delta in deltas {
            gpu.egui_renderer
                .update_texture(&gpu.device, &gpu.queue, *id, delta);
        }
    }
    for id in &full_output.textures_delta.free {
        gpu.egui_renderer.free_texture(id);
    }
    full_output.textures_delta.clear();

    // Capture de l'essai automatique : AVANT la surface, qu'une fenêtre invisible peut refuser
    // (`Occluded`) — la capture ne dépend que de la frame peinte, pas de sa présentation.
    if let Some(path) = gpu.capture_to.take() {
        let size = [gpu.config.width, gpu.config.height];
        let result = capture_png(gpu, &paint_jobs, size, full_output.pixels_per_point, &path);
        match result {
            Ok(()) => tracing::info!("[autotest] capture écrite : {}", path.display()),
            Err(err) => tracing::warn!("[autotest] capture ratée ({}) : {err}", path.display()),
        }
    }

    let output_frame = match gpu.surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(frame) => frame,
        wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
        wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
            // Constaté côté Windows (DXGI renvoie couramment `Occluded` pour une fenêtre
            // `AlwaysOnTop` qui vient de recevoir un changement de style étendu sans qu'aucune
            // entrée utilisateur ne lui soit adressée, voir `main.rs`) : sur `DXGI_STATUS_OCCLUDED`
            // (guide officiel), arrêter de dessiner MAIS continuer à sonder périodiquement pour
            // détecter la fin de l'occlusion — cette frame-ci est perdue.
            //
            // **Correctif 2026-09-06** (retour utilisateur : un overlay « gèle » ou perd le survol
            // dès que l'autre reprend le premier plan) : l'ancien code rappelait `request_redraw()`
            // ICI MÊME, sans aucun délai. Résultat : tant que la fenêtre restait occluse — ce qui
            // arrive précisément à chaque bascule topmost entre les DEUX overlays (le changement de
            // style qui déclenche `Occluded`, voir ci-dessus) — ce redessin immédiat en reprovoquait
            // aussitôt un autre, en boucle SERRÉE, sur la boucle winit MONO-THREAD partagée par
            // TOUTES les fenêtres overlay (une seule `App`/`run_app`, voir `main.rs`). Cette boucle
            // de réessai monopolisait le thread au lieu de rendre la main à `about_to_wait`/
            // `ControlFlow::WaitUntil`, empêchant les événements (survol, clic) de l'AUTRE fenêtre
            // d'être traités tant qu'elle durait — exactement le gel observé. On borne désormais le
            // délai avant nouvelle tentative à un sondage périodique court plutôt qu'un redessin
            // instantané : imperceptible pour l'utilisateur une fois l'occlusion levée, mais laisse
            // enfin la boucle d'événements respirer entre deux essais (§6.1 : pas de boucle de rendu
            // continue — ce correctif restaure ce principe, que l'ancien code violait justement pour
            // une fenêtre occluse). Le mécanisme de délai existe déjà (`next_redraw_at` côté
            // appelant, voir sa doc) : inutile de forcer `request_redraw()` nous-mêmes, il suffit de
            // renvoyer un délai borné. Comportement générique wgpu, pas spécifique à un backend :
            // traité pareil quel que soit l'OS qui exécute ce code.
            const OCCLUDED_RETRY_INTERVAL: std::time::Duration =
                std::time::Duration::from_millis(150);
            // `info!` une seule fois à l'ENTRÉE dans l'occlusion (jamais à chaque essai de 150 ms,
            // qui spammerait le journal pour rien) — voir la doc de `GpuState::occluded_since`.
            if gpu.occluded_since.is_none() {
                gpu.occluded_since = Some(now);
                tracing::info!(
                    "[occlusion] fenêtre « {} » occluse/timeout — sondage toutes les {}ms",
                    window.title(),
                    OCCLUDED_RETRY_INTERVAL.as_millis()
                );
            }
            return (repaint_delay.min(OCCLUDED_RETRY_INTERVAL), outcome);
        }
        wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
            gpu.surface.configure(&gpu.device, &gpu.config);
            // Cette frame-ci (celle qui portait le changement — opacité, taille, n'importe quel
            // contenu) est purement et simplement PERDUE, jamais présentée. Sans redemander
            // explicitement un redessin ici, plus rien ne le fait tant qu'un événement SANS
            // RAPPORT ne survient par ailleurs (§6.1 : pas de boucle de rendu continue).
            // `request_redraw` ici force une nouvelle tentative dès le prochain tour de la boucle
            // d'événements, sur la surface qui vient d'être reconfigurée juste au-dessus.
            window.request_redraw();
            return (repaint_delay, outcome);
        }
        wgpu::CurrentSurfaceTexture::Validation => {
            // PAS de `request_redraw` ici, contrairement à Outdated/Lost ci-dessus : cette
            // branche ne reconfigure rien, donc rien ne garantit qu'une nouvelle tentative
            // réussirait mieux que celle-ci — redemander sans arrêt un redessin qui échouerait à
            // nouveau à chaque tick reviendrait à la boucle de rendu continue que cette
            // architecture évite justement (§6.1). Se contente de journaliser.
            tracing::warn!("get_current_texture: erreur de validation");
            return (repaint_delay, outcome);
        }
    };
    // Sortie de l'occlusion (voir son entrée ci-dessus) : cette frame-ci a réussi
    // `get_current_texture()`, donc l'occlusion — si elle avait commencé — vient de se terminer.
    if let Some(since) = gpu.occluded_since.take() {
        tracing::info!(
            "[occlusion] fenêtre « {} » de nouveau visible après {:?}",
            window.title(),
            since.elapsed()
        );
    }
    let view = output_frame
        .texture
        .create_view(&wgpu::TextureViewDescriptor::default());

    let screen_descriptor = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [gpu.config.width, gpu.config.height],
        pixels_per_point: full_output.pixels_per_point,
    };

    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("overlay-ui-encoder"),
        });
    gpu.egui_renderer.update_buffers(
        &gpu.device,
        &gpu.queue,
        &mut encoder,
        &paint_jobs,
        &screen_descriptor,
    );

    {
        let mut render_pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("overlay-ui-egui-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            })
            .forget_lifetime();
        gpu.egui_renderer
            .render(&mut render_pass, &paint_jobs, &screen_descriptor);
    }

    gpu.queue.submit(Some(encoder.finish()));
    gpu.queue.present(output_frame);
    (repaint_delay, outcome)
}

/// Recrée `gpu.surface` de zéro à partir de `gpu.instance` (même `device`/`queue` conservés,
/// aucun besoin de re-négocier un adaptateur) et la reconfigure aussitôt — voir la doc de
/// `GpuState::instance` pour la raison : un simple `gpu.surface.configure()` répété sur la MÊME
/// `Surface` ne suffit PAS à rejouer `IDCompositionVisual::SetContent` +
/// `IDCompositionDevice::Commit()` sous Windows (chemin `ResizeBuffers` de wgpu-hal, qui les
/// saute délibérément une fois la surface déjà configurée une première fois).
///
/// **Diagnostic 2026-09-06** (retour utilisateur, plusieurs sessions) : une fenêtre restée
/// `HWND_NOTOPMOST` un moment, puis repromue `HWND_TOPMOST`, pouvait continuer à présenter des
/// frames "avec succès" (`get_current_texture()` ne renvoyait jamais `Occluded`/`Timeout` — voir
/// `GpuState::occluded_since`, jamais atteint dans ces sessions) sans jamais réellement réapparaître
/// à l'écran, jusqu'à une interaction quelconque de l'utilisateur dessus. Hypothèse la plus
/// probable trouvée en lisant `vendor/wgpu-hal-30.0.1/src/dx12/mod.rs` : DWM peut ne pas avoir
/// (re)composé le visual DirectComposition de cette fenêtre pendant sa période `NOTOPMOST`, et
/// rien ne force `SetContent`/`Commit` à être rejoués depuis la toute première configuration —
/// recréer la `Surface` à chaque repromotion (voir `main.rs::App::sync_topmost`) force ce chemin.
///
/// Réservé à cet appel PONCTUEL (à la repromotion, pas à chaque frame ni à chaque redimensionnement
/// — `reconfigure_surface`/`surface.configure()` restent largement suffisants et bien moins coûteux
/// pour ces deux cas) : recréer une `Surface` a un coût réel (nouvelle négociation DXGI), pas
/// justifié pour un événement qui se produit au plus quelques fois par minute. Spécifique à
/// `main.rs` (Windows/DirectComposition) : `wakfu-companion-overlay-x11.rs` ne l'appelle pas,
/// X11/EWMH n'ayant pas cette limitation de composition (pas de `Commit` séparé à rejouer).
pub fn recreate_surface(gpu: &mut GpuState, window: &std::sync::Arc<winit::window::Window>) {
    match gpu.instance.create_surface(std::sync::Arc::clone(window)) {
        Ok(surface) => {
            gpu.surface = surface;
            gpu.surface.configure(&gpu.device, &gpu.config);
        }
        Err(err) => {
            // Jamais fatal : la fenêtre continue avec son ANCIENNE surface (toujours valide,
            // juste peut-être pas recomposée par DWM) plutôt que de planter tout l'overlay pour
            // un correctif qui reste, par nature, best-effort.
            tracing::warn!("recreate_surface : échec de recréation de la surface : {err}");
        }
    }
}

/// **Règle `set_cursor_hittest` d'une fenêtre sur ce qu'elle a peint** (voir `crate::hit_region`)
/// — appelé par les deux hôtes à chaque tick, pour les fenêtres de jeu (Combat, Suivi, Récap,
/// bouton œil). `allowed` est `false` en mode clic-traversant global : la fenêtre ne capte alors
/// rien, comme avant. `cursor` est le curseur d'ÉCRAN en pixels physiques.
///
/// Renvoie `true` quand l'état a changé : l'hôte doit alors redessiner la fenêtre, egui venant
/// d'apprendre que le pointeur est arrivé ou reparti. Une fenêtre traversante ne reçoit plus
/// d'événement souris ; sans ce relais, le survol n'apparaîtrait qu'au mouvement suivant — et un
/// clic donné sans bouger n'aurait pas de position —, et une infobulle resterait ouverte sur un
/// pointeur que la fenêtre ne voit plus.
pub fn sync_hit_test(
    gpu: &mut GpuState,
    window: &winit::window::Window,
    allowed: bool,
    cursor: Option<(i32, i32)>,
) -> bool {
    use winit::event::{DeviceId, WindowEvent};
    let local = cursor.and_then(|(x, y)| {
        let origin = window.inner_position().ok()?;
        Some(winit::dpi::PhysicalPosition::new(
            f64::from(x - origin.x),
            f64::from(y - origin.y),
        ))
    });
    let scale = window.scale_factor();
    let wanted = allowed
        && crate::hit_region::wants_hit_test(
            &gpu.hit_region,
            local.map(|pos| egui::pos2((pos.x / scale) as f32, (pos.y / scale) as f32)),
        );
    if gpu.hit_test == Some(wanted) {
        return false;
    }
    if let Err(err) = window.set_cursor_hittest(wanted) {
        tracing::warn!("set_cursor_hittest a échoué : {err}");
        return false;
    }
    let first = gpu.hit_test.is_none();
    gpu.hit_test = Some(wanted);
    if first {
        return false;
    }
    let device_id = DeviceId::dummy();
    let event = match (wanted, local) {
        (true, Some(position)) => WindowEvent::CursorMoved {
            device_id,
            position,
        },
        (true, None) => return true,
        (false, _) => WindowEvent::CursorLeft { device_id },
    };
    let _ = gpu.egui_winit.on_window_event(window, &event);
    true
}

/// Peint `paint_jobs` dans une texture hors écran et l'écrit en PNG (essai automatique, voir
/// `crate::autotest`). Les octets sont relus tels quels : alpha prémultiplié, comme la surface —
/// la fenêtre d'historique est opaque, seuls ses coins arrondis sont transparents.
fn capture_png(
    gpu: &mut GpuState,
    paint_jobs: &[egui::ClippedPrimitive],
    size: [u32; 2],
    pixels_per_point: f32,
    path: &std::path::Path,
) -> Result<(), String> {
    let [width, height] = size;
    let format = gpu.config.format;
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("overlay-ui-autotest-capture"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let screen_descriptor = egui_wgpu::ScreenDescriptor {
        size_in_pixels: size,
        pixels_per_point,
    };
    // Lignes alignées sur 256 octets, exigence de `copy_texture_to_buffer`.
    let unpadded = width * 4;
    let padded =
        unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("overlay-ui-autotest-readback"),
        size: u64::from(padded) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("overlay-ui-autotest-encoder"),
        });
    gpu.egui_renderer.update_buffers(
        &gpu.device,
        &gpu.queue,
        &mut encoder,
        paint_jobs,
        &screen_descriptor,
    );
    {
        let mut render_pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("overlay-ui-autotest-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            })
            .forget_lifetime();
        gpu.egui_renderer
            .render(&mut render_pass, paint_jobs, &screen_descriptor);
    }
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit(Some(encoder.finish()));
    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|err| err.to_string())?;
    rx.recv()
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())?;
    let mut rgba = Vec::with_capacity((unpadded * height) as usize);
    {
        let data = slice.get_mapped_range().map_err(|err| err.to_string())?;
        for row in data.chunks(padded as usize) {
            rgba.extend_from_slice(&row[..unpadded as usize]);
        }
    }
    buffer.unmap();
    let bgra = matches!(
        format,
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    );
    if bgra {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
    }
    image::RgbaImage::from_raw(width, height, rgba)
        .ok_or("tampon de capture incomplet")?
        .save(path)
        .map_err(|err| err.to_string())
}
