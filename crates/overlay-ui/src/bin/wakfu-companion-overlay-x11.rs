//! `wakfu-companion-overlay-x11` — binaire Linux/X11 (docs/plan-architecture.md §17.2, Niveau 2 :
//! critère de sortie de S3, point « multi-fenêtres réel côté `overlay-ui` »). Réutilise de la LIB
//! tout ce qui ne dépend pas de l'OS (voir la doc de `lib.rs`) : `frame::render`, `engine_thread::
//! spawn_engine_thread`, `game_window` n'est PAS réutilisé ici — voir plus bas pourquoi ce binaire
//! parle directement à `overlay_platform::linux::x11` — `panels`, `render_content`, `logging`.
//! Fenêtrage réel via winit natif X11 (`WindowLevel`, `set_cursor_hittest`, `with_x11_window_type`)
//! — mêmes primitives déjà validées par `spikes/s3-window-linux/`, voir son README pour la preuve
//! programmatique sous Xvfb (Shape, stacking, focus).
//!
//! **Threads de fond et Carte depuis le 2026-09-14** : les threads de fond sont partagés avec
//! Windows (`overlay_ui::background`) et la Carte (`OverlayKind::Login`, `panels::login`, §9.1
//! undecies du plan) est câblée ici comme là-bas : écran de chargement au lancement, overlays de
//! jeu dès la fin du démarrage (`App::sync_session_windows`). Aucun compte n'est demandé ni gardé
//! depuis le 2026-11-29 (voir `main.rs`). Le fenêtrage OS de cette fenêtre est dupliqué (comme tout le
//! fenêtrage de ce fichier, voir `lib.rs`) : fenêtre X11 ordinaire (pas `Utility`), donc présente
//! dans la barre des tâches, centrée sur l'écran principal, icône de fenêtre = logo du site.
//!
//! **Icône de zone de notification (2026-09-18)** : `overlay_ui::linux_tray`, via `ksni`
//! (StatusNotifierItem/DBus, pure Rust) plutôt que `tray-icon` (GTK/libappindicator sous Linux,
//! écarté pour cette raison). Même menu que Windows — Options / Historique / Mise à jour /
//! Quitter (`App::install_tray`/`handle_tray_menu`) — affiché nativement par tout
//! hôte SNI (KDE Plasma, Discord en est un exemple courant). Sans hôte SNI (GNOME sans extension, Game
//! Mode/Gamescope), la pose échoue silencieusement (`tracing::warn!`, jamais fatal) et les
//! anciens accès restent valables : raccourci global, fermeture de la Carte (`CloseRequested`)
//! ou Ctrl+C pour quitter.
//!
//! **Fenêtre d'historique en processus à part (2026-11-27)** — portage de `main.rs`, voir
//! `docs/plan-historique-local.md` §7 : l'entrée « Historique » du menu relance ce même binaire
//! avec `--historique[=onglet]` (`launch_history_process`). Ce processus-là est « autonome »
//! (`App::standalone`) : son propre verrou (`single_instance::history_guard`), ni moteur, ni
//! compte, ni synchronisation, ni mise à jour, ni icône de notification, raccourcis globaux
//! suspendus, `wakfu.log` jamais cherché ; il n'ouvre que la fenêtre d'historique
//! (`App::open_history_window`, fenêtre X11 ordinaire) et se termine avec elle. L'essai
//! automatique invisible (`--autotest`, `overlay_ui::autotest`) n'est pas porté ici.
//!
//! **Ce qui reste propre à Windows, documenté honnêtement (§17.2 « État ») :**
//! - Pas de hotkey rafraîchissement/détails (`ShortcutAction::LINUX_SUPPORTED` seulement :
//!   bascule, sortie, Options, sélection multiple du bandeau, invitation/suivi multicompte) —
//!   les autres restent personnalisables et persistées, simplement inertes ici.
//!
//! Ce que ce binaire couvre RÉELLEMENT (pas un stub, pas un panneau de diagnostic comme le spike
//! S3) : ingestion + moteur réels sur un vrai `wakfu.log`, icônes réelles d'objets/monstres
//! (`RemoteIconStore::spawn`), panneaux Combat/Suivi réels
//! (`paint_content`, la même fonction que Windows et qu'`overlay-testkit`), une fenêtre overlay
//! PAR fenêtre de jeu trouvée créée/détruite dynamiquement (`sync_windows`, même politique que
//! `main.rs::App::sync_windows`), ancrage identique (bord gauche pour Combat, bord haut pour
//! Suivi), topmost focus-aware avec délai de grâce (`overlay_platform::linux::topmost::decide`,
//! déjà testé unitairement) et click-through réel (`Window::set_cursor_hittest`, extension Shape
//! X11 sous le capot — voir `spikes/s3-window-linux/README.md` §"Click-through").

#[cfg(not(target_os = "windows"))]
fn main() {
    linux_main::run();
}

#[cfg(target_os = "windows")]
fn main() {
    eprintln!(
        "wakfu-companion-overlay-x11 est réservé à Linux/X11 (voir docs/plan-architecture.md \
         §17.2) — utilisez le binaire wakfu-companion-overlay sous Windows."
    );
    std::process::exit(1);
}

#[cfg(not(target_os = "windows"))]
mod linux_main {
    use std::collections::HashMap;
    use std::env;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::thread;

    use arc_swap::ArcSwap;
    use egui_wgpu::wgpu;
    use global_hotkey::GlobalHotKeyEvent;
    use overlay_engine::{CatalogIndex, DungeonIndex, SessionSnapshot, WatchlistEntry};
    use overlay_ingest::discovery;
    use overlay_platform::linux::topmost::{self, TopmostAction, TopmostState};
    use overlay_platform::linux::x11::{GameRect, GameWindowTracker};
    use overlay_sync::update::{apply as update_apply, UpdateStatus};
    use overlay_ui::avatars::AvatarAtlas;
    use overlay_ui::background::{
        spawn_history_thread, spawn_legacy_session_thread, spawn_referentiel_thread,
        spawn_update_thread, UpdateCommand,
    };
    use overlay_ui::build_info;
    use overlay_ui::chat_command::{self, ChatCommand};
    use overlay_ui::click_through_placement;
    use overlay_ui::combat_placement;
    use overlay_ui::config;
    use overlay_ui::engine_thread::{
        spawn_engine_thread, EngineCommand, EngineHandles, SharedAlertProfile, SharedChatFilters,
        SharedRosterDraft, WatchlistCompleted, WatchlistDefinitions,
    };
    use overlay_ui::frame::{render, sync_hit_test, GpuState};
    use overlay_ui::game_servers::GameServers;
    use overlay_ui::logging;
    use overlay_ui::panels;
    use overlay_ui::panels::alerts_tab;
    use overlay_ui::panels::chat_tab;
    use overlay_ui::panels::click_through;
    use overlay_ui::panels::combat::{CombatMetric, CombatSide};
    use overlay_ui::panels::combat_frame::CombatFrame;
    use overlay_ui::panels::feature_switch::FeatureToggles;
    use overlay_ui::panels::login::{self, LoginState};
    use overlay_ui::panels::notifications::AlertMutes;
    use overlay_ui::panels::options_modal::{self, OptionsModalAction, OptionsModalState};
    use overlay_ui::panels::personnages_tab::{PersonnagesAvailability, PersonnagesTabState};
    use overlay_ui::panels::suivi_groups;
    use overlay_ui::panels::suivi_tab;
    use overlay_ui::panels::watchlist::WatchlistToast;
    use overlay_ui::portraits::PortraitAtlas;
    use overlay_ui::quest_host::QuestRuntime;
    use overlay_ui::quest_placement;
    use overlay_ui::recap_placement;
    use overlay_ui::recap_session::{self, RecapSession};
    use overlay_ui::remote_icons::{RemoteIconStore, RemoteIconTextures};
    use overlay_ui::render_content;
    use overlay_ui::render_content::{OverlayKind, RenderContent, ResetTarget, UserEvent};
    use overlay_ui::shortcuts::{ShortcutAction, ShortcutBindings, ShortcutRegistry};
    use overlay_ui::startup::StartupProgress;
    use overlay_ui::ui_icons::{self, UiIcons};
    use overlay_ui::watchlist_placement;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::application::ApplicationHandler;
    use winit::dpi::PhysicalPosition;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::platform::x11::{EventLoopBuilderExtX11, WindowAttributesExtX11, WindowType};
    use winit::window::{Icon, Window, WindowAttributes, WindowId, WindowLevel};

    // Combinaisons : voir `overlay_ui::shortcuts` (personnalisables depuis le 2026-09-13, onglet
    // « Raccourcis » de la fenêtre Options). Ce binaire n'enregistre que les actions de
    // `ShortcutAction::LINUX_SUPPORTED` — bascule, quitter, Options et la sélection multiple du
    // bandeau ; les autres n'ont pas de câblage ici (voir la doc de module).
    /// Même cadence que Windows (§6.5 du plan) : 20 Hz pour l'ancrage/topmost/hotkey.
    /// Écart entre deux images pendant qu'une tuile du Suivi célèbre son aboutissement — 60 Hz,
    /// voir `main.rs`. Demandé le temps de la célébration seulement, jamais en continu.
    const COMPLETION_FRAME: std::time::Duration = std::time::Duration::from_millis(16);

    const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);

    /// Taille d'ouverture de la fenêtre d'historique (points logiques) — voir
    /// `main.rs::HISTORY_WINDOW_SIZE`, même valeur : celle des pages du site.
    const HISTORY_WINDOW_SIZE: (f64, f64) = (1100.0, 820.0);
    /// Voir `main.rs::HISTORY_WINDOW_MIN_SIZE` : en deçà, les tableaux des vues ne tiennent plus.
    const HISTORY_WINDOW_MIN_SIZE: (f64, f64) = (720.0, 480.0);

    /// Voir `main.rs::winit_resize_direction` — le bord de la fenêtre d'historique saisi par la
    /// souris, d'egui vers winit (qui le confie au gestionnaire de fenêtres, `_NET_WM_MOVERESIZE`).
    fn winit_resize_direction(direction: egui::ResizeDirection) -> winit::window::ResizeDirection {
        use egui::ResizeDirection as E;
        use winit::window::ResizeDirection as W;
        match direction {
            E::North => W::North,
            E::South => W::South,
            E::East => W::East,
            E::West => W::West,
            E::NorthEast => W::NorthEast,
            E::NorthWest => W::NorthWest,
            E::SouthEast => W::SouthEast,
            E::SouthWest => W::SouthWest,
        }
    }

    /// Voir `main.rs::App::follows_hit_region`.
    fn follows_hit_region(kind: OverlayKind) -> bool {
        matches!(
            kind,
            OverlayKind::Combat
                | OverlayKind::Watchlist
                | OverlayKind::Recap
                | OverlayKind::ClickThrough
                | OverlayKind::Quest
        )
    }
    // Hauteur élargie de `render_content::COMBAT_TOP_MARGIN` (2026-09-06, retour utilisateur :
    // tooltips du switch Alliés/Ennemis affichées en dessous faute de place au-dessus, même
    // correctif que `main.rs::WINDOW_SIZE`) — voir sa doc.
    const WINDOW_SIZE: (f64, f64) = (420.0, 480.0 + render_content::COMBAT_TOP_MARGIN as f64);
    // Voir `main.rs::WATCHLIST_HEIGHT` — même réserve sous la bande pour ses infobulles.
    // Le gabarit du bandeau Suivi (hauteur, marge, plafonds, ancrage à 28 px du haut) vit dans
    // `overlay_ui::watchlist_placement` depuis le 2026-09-28, partagé avec `main.rs` : il y avait
    // gagné une position libre, une orientation et une extension au survol.
    // `GAME_EDGE_MARGIN_PX` (12 px ici, 0 sous Windows depuis le 2026-09-04) a disparu le
    // 2026-09-17 avec l'ancrage du panneau Combat, parti dans `overlay_ui::combat_placement` :
    // la marge y est nulle des deux côtés, comme l'utilisateur l'avait demandé pour Windows —
    // ce binaire ne l'avait jamais suivi.
    // L'ancrage du bloc Récap et le décalage que l'utilisateur lui donne à la souris
    // (2026-09-17) vivent dans `overlay_ui::recap_placement`, partagé avec `main.rs` :
    // `DEFAULT_OFFSET` a remplacé les constantes `GAME_RECAP_*_MARGIN_PX` qui étaient ici, et
    // porte tout leur relevé sur capture.

    /// Voir `main.rs::format_alert_duration` — dupliqué, comme le reste du fenêtrage.
    fn format_alert_duration(seconds: f32) -> String {
        if seconds.fract().abs() < f32::EPSILON {
            format!("{}", seconds as i64)
        } else {
            format!("{seconds:.1}").replace('.', ",")
        }
    }

    struct OverlayWindow {
        window: Arc<Window>,
        gpu: GpuState,
        kind: OverlayKind,
        portraits: PortraitAtlas,
        combat_frame: CombatFrame,
        icons: UiIcons,
        /// Les bustes de classe de l'onglet « Personnages » — **`Some` seulement pour la fenêtre
        /// Options**, la seule qui les affiche (voir `overlay_ui::avatars`, doc de module) : 36 PNG
        /// décodés et 1,8 Mo de textures par fenêtre de jeu seraient payés pour rien.
        avatars: Option<AvatarAtlas>,
        remote_icon_textures: RemoteIconTextures,
        combat_side: CombatSide,
        /// Grandeur mesurée par le panneau Combat — dégâts, armure donnée ou soins (voir
        /// `panels::combat::CombatMetric`). Un état par fenêtre, comme `combat_side` : deux
        /// personnages peuvent regarder deux grandeurs différentes du même combat.
        combat_metric: CombatMetric,
        /// État de la modale Options (2026-09-08) — `Some` UNIQUEMENT pour `kind ==
        /// OverlayKind::Options`, voir `App::open_options_modal`.
        options_state: Option<OptionsModalState>,
        /// État de la fenêtre de connexion — `Some` UNIQUEMENT pour `kind == OverlayKind::Login`,
        /// voir `App::create_login_window` (même règle qu'`options_state`).
        login_state: Option<LoginState>,
        /// Dernière hauteur demandée pour la fenêtre de connexion — voir `main.rs`.
        last_login_height: Option<f32>,
        /// XID X11 de la fenêtre de jeu — équivalent du `hwnd` côté Windows (voir
        /// `overlay_platform::linux::x11::GameWindowInfo`).
        ///
        /// **Renseigné pour la modale Options aussi depuis le 2026-09-12** : elle est rattachée à
        /// la fenêtre depuis laquelle on l'a ouverte, comme n'importe quel overlay. Elle portait
        /// `0` jusque-là, ce qui obligeait `sync_windows`/`sync_topmost` à l'exclure de toute leur
        /// logique — et la laissait au-dessus de TOUT, y compris quand l'utilisateur était passé
        /// sur une autre application. Reste `0` pour la fenêtre de connexion et pour la modale
        /// ouverte sans aucun client à l'écran (2026-09-17, voir `is_detached`).
        game_window: u32,
        game_rect: GameRect,
        character_name: String,
        last_position: Option<PhysicalPosition<i32>>,
        last_watchlist_width: Option<f64>,
        last_watchlist_height: Option<f64>,
        /// L'état du bandeau Suivi à sa dernière frame, et le gabarit qui en est sorti — voir
        /// `main.rs::OverlayWindow::watchlist_state`.
        watchlist_state: Option<watchlist_placement::StripState>,
        watchlist_plan: Option<watchlist_placement::Plan>,
        /// Le bouton œil est survolé : sa fenêtre est étendue pour son infobulle — voir
        /// `main.rs::OverlayWindow::click_through_hovered`.
        click_through_hovered: bool,
        /// Voir `main.rs::OverlayWindow::last_recap_height` — la hauteur que le bloc Récap a
        /// mesurée à sa dernière frame.
        last_recap_height: Option<f32>,
        /// La fenêtre est-elle actuellement affichée ? — toujours `true` sauf pour une fenêtre
        /// `Combat` hors combat quand l'option est décochée (le défaut), voir
        /// `App::sync_panel_visibility`. Même rôle que dans `main.rs` : éviter un `set_visible`
        /// par tick alors que rien n'a changé.
        visible: bool,
        /// État topmost/délai de grâce — voir `overlay_platform::linux::topmost` (7 tests
        /// unitaires, déjà couvert avant ce binaire).
        topmost_state: TopmostState,
        next_redraw_at: Option<std::time::Instant>,
    }

    impl OverlayWindow {
        /// Voir `main.rs::OverlayWindow::is_detached` : aucune fenêtre de jeu derrière
        /// (`game_window == 0`) — la fenêtre de connexion, et la fenêtre Options ouverte sans
        /// client Wakfu à l'écran (2026-09-17). Laissée en place par `sync_windows`, jamais
        /// rétrogradée par `sync_topmost`.
        fn is_detached(&self) -> bool {
            self.game_window == 0
        }
    }

    struct App {
        windows: HashMap<WindowId, OverlayWindow>,
        /// Voir `overlay_ui::shortcuts::ShortcutRegistry` (partagé avec `main.rs`) — combinaisons
        /// effectives, enregistrement auprès de l'OS et table `id -> action`.
        hotkeys: ShortcutRegistry,
        hotkey_events: &'static global_hotkey::GlobalHotKeyEventReceiver,
        interactive: bool,
        snapshot: Arc<ArcSwap<SessionSnapshot>>,
        watchlist: Arc<ArcSwap<Vec<WatchlistEntry>>>,
        watchlist_toast: Arc<ArcSwap<Option<WatchlistToast>>>,
        /// Sélection multiple du bandeau — ici et pas dans `OverlayWindow` : elle se pilote aussi
        /// au raccourci global, qui arrive par la boucle d'événements sans savoir quelle fenêtre
        /// existe. Il n'y a de toute façon qu'un bandeau Suivi à la fois.
        watchlist_selection: panels::watchlist::WatchlistSelection,
        /// **Les célébrations de complétion en cours** (2026-09-17) — alimentées par
        /// `completions_rx`, avancées par `tick_watchlist_completions`, lues par le rendu du bandeau.
        watchlist_completions: panels::watchlist::WatchlistCompletions,
        /// Par où les complétions arrivent du thread Engine — voir
        /// `engine_thread::WatchlistCompleted`.
        completions_rx: mpsc::Receiver<WatchlistCompleted>,
        /// Voir `main.rs::App::watchlist_definitions_rx` (2026-09-30).
        watchlist_definitions_rx: mpsc::Receiver<WatchlistDefinitions>,
        /// Voir `main.rs::App::watchlist_groups`.
        watchlist_groups: config::WatchlistGroupsConfig,
        /// Voir `main.rs::App::suivi_groups_enabled`.
        suivi_groups_enabled: bool,
        /// La case « Activer la prise en compte des invendus de l'hôtel de vente » EN VIGUEUR —
        /// voir `config::OverlayConfig::suivi_track_hdv_retrievals`.
        suivi_track_hdv_retrievals: bool,
        /// Voir `main.rs::App::watchlist_counter_edit` — le brouillon de la modale d'édition d'un
        /// compteur (2026-10-05).
        watchlist_counter_edit: Option<panels::counter_edit::CounterEditState>,
        catalog: Arc<ArcSwap<CatalogIndex>>,
        remote_icons: RemoteIconStore,
        /// Avancement des chargements initiaux — voir `overlay_ui::startup`.
        startup: Arc<StartupProgress>,
        /// État de la mise à jour automatique — voir `main.rs::App::update_status`.
        update_status: Arc<ArcSwap<UpdateStatus>>,
        update_command_tx: mpsc::Sender<UpdateCommand>,
        /// Voir `main.rs::App::auto_update`.
        auto_update: bool,
        /// Voir `main.rs::App::verbose_log`.
        verbose_log: bool,
        /// Profil d'alerte et recherches de chat du compte — voir `main.rs::App::alert_profile`.
        alert_profile: SharedAlertProfile,
        chat_filters: SharedChatFilters,
        /// Le roster du compte sous sa forme éditable, pour l'onglet « Personnages » — voir
        /// `engine_thread::SharedRosterDraft`.
        roster_draft: SharedRosterDraft,
        /// Les serveurs de jeu proposés par le sélecteur du même onglet — voir
        /// `GameServers::embedded`.
        game_servers: Arc<ArcSwap<GameServers>>,
        /// Voir la doc de `AppState::settings_tx` — permet à `validate_and_commit_options`
        /// d'envoyer `EngineCommand::ChangeLogPath` sans redémarrer tout le binaire.
        settings_tx: mpsc::Sender<EngineCommand>,
        log_path: PathBuf,
        /// Le panneau Combat reste-t-il affiché en dehors des combats ? — réglage LOCAL persisté
        /// (`config::OverlayConfig::combat_always_visible`), même politique que `main.rs` : lu au
        /// démarrage, remplacé à la validation de la fenêtre Options, `false` par défaut.
        combat_always_visible: bool,
        /// Le panneau Combat est-il posé à DROITE de la fenêtre de jeu ? — réglage LOCAL persisté
        /// (`config::OverlayConfig::combat_on_right`), même politique que `main.rs` : ancrage de la
        /// fenêtre (`anchor_position`) et miroir de son contenu (`overlay_ui::mirror`).
        combat_on_right: bool,
        /// Voir `main.rs::App::combat_position_y` — la hauteur du panneau Combat (2026-09-17).
        combat_position_y: Option<i32>,
        /// Voir `main.rs::App::combat_locked` — le cadenas du panneau Combat.
        combat_locked: bool,
        /// Le panneau Combat est-il réduit ? — sa flèche de repli (`config::OverlayConfig::combat_collapsed`).
        combat_collapsed: bool,
        /// Le glissement du panneau en cours, s'il y en a un — voir `CombatDragState`.
        combat_drag: Option<CombatDragState>,
        /// Prévenir par une notification du système qu'un personnage doit jouer ? — réglage LOCAL
        /// persisté (`config::OverlayConfig::turn_notification`), même politique que
        /// `combat_always_visible`.
        turn_notification: bool,
        /// Voir `AppState::turn_notification_muted`.
        turn_notification_muted: bool,
        /// Les trois interrupteurs de fonctionnalité — voir `main.rs::App::features`, même
        /// politique et mêmes deux effets (bandeau sans tuile, alertes en sourdine).
        features: FeatureToggles,
        /// Les deux sourdines — voir `main.rs::App::alert_mutes`, même politique et même effet
        /// unique : le thread Engine ne joue plus le son de l'alerte concernée, sa carte reste.
        alert_mutes: AlertMutes,
        /// Les quatre volumes — voir `main.rs::App::alert_volumes`.
        alert_volumes: overlay_ui::alert_sound::AlertVolumes,
        /// Réglages de la carte d'alerte de chat en vigueur — voir `main.rs::App::chat_toast`.
        chat_toast: chat_tab::ChatToastSettings,
        /// Réglages de la carte de décompte à zéro en vigueur — voir
        /// `main.rs::App::countdown_toast`.
        countdown_toast: suivi_tab::CountdownToastSettings,
        /// **Ce que devient un suivi complété** EN VIGUEUR (retrait, animation) — même provenance et
        /// même politique que `countdown_toast`. Lu par `about_to_wait` à chaque complétion reçue du
        /// thread Engine : c'est lui qui décide s'il y a une célébration à jouer et un retrait à
        /// envoyer (voir `panels::suivi_tab::CompletionSettings`).
        completion: suivi_tab::CompletionSettings,
        game_window: GameWindowTracker,
        /// Le scan précédent trouvait au moins une fenêtre de jeu — voir
        /// `main.rs::App::game_was_present`.
        game_was_present: bool,
        /// La session du Récap — voir `main.rs::App::recap_session` (2026-09-17).
        recap_session: RecapSession,
        /// Où l'utilisateur a posé la bande Récap — voir `main.rs::App::recap_position`
        /// (2026-09-17) : décalage du bloc depuis le coin de la zone cliente du jeu, `None` tant
        /// qu'il ne l'a pas déplacée, une seule position pour toutes les fenêtres de jeu.
        recap_position: Option<(i32, i32)>,
        /// Voir `main.rs::App::recap_locked` — le cadenas de la bande Récap (2026-09-17).
        recap_locked: bool,
        /// Le glissement de la bande en cours, s'il y en a un — voir `RecapDragState`.
        recap_drag: Option<RecapDragState>,
        /// Où l'utilisateur a posé le bouton œil — voir `main.rs::App::click_through_position`.
        click_through_position: Option<(i32, i32)>,
        /// Le glissement du bouton œil en cours, s'il y en a un.
        click_through_drag: Option<RecapDragState>,
        /// Le suivi des quêtes — voir `main.rs::App::quest`.
        quest: QuestRuntime,
        /// Le glissement du panneau des quêtes en cours, s'il y en a un.
        quest_drag: Option<RecapDragState>,
        /// Où l'utilisateur a posé le bandeau Suivi — voir `main.rs::App::watchlist_position`.
        watchlist_position: Option<(i32, i32)>,
        /// Le bandeau Suivi est-il vertical ? — voir `main.rs::App::watchlist_vertical`.
        watchlist_vertical: bool,
        /// Le glissement du bandeau Suivi en cours, s'il y en a un.
        watchlist_drag: Option<RecapDragState>,
        banner_printed: bool,
        /// Dialogue de fichier natif (`rfd`) en cours, le cas échéant — voir
        /// `App::start_file_dialog`. Un seul à la fois (une seule modale Options peut être ouverte,
        /// voir `open_options_modal`), sondé sans bloquer à chaque `about_to_wait` (même motif que
        /// `hotkey_events`).
        pending_dialog: Option<mpsc::Receiver<Option<PathBuf>>>,
        /// Résolution des ingrédients d'une recette en vol — voir `main.rs::App::pending_recipe`.
        pending_recipe: Option<(
            WindowId,
            mpsc::Receiver<Vec<overlay_engine::RecipeIngredient>>,
        )>,
        /// Écran de mise à jour ouvert à la demande — voir `main.rs::App::manual_update`, même
        /// rôle et même effet sur `sync_session_windows`.
        ///
        /// **Aucun déclencheur sous Linux aujourd'hui** : cet écran s'ouvre par l'entrée « Mise à
        /// jour » du menu de la zone de notification, et cet hôte n'en a pas (voir la doc de
        /// module). La mécanique est portée quand même — les deux hôtes ne divergent pas, et le
        /// jour où un accès Linux existe (raccourci, bouton d'un panneau), il n'y a qu'à poser ce
        /// drapeau.
        ///
        /// **Déclencheur posé le 2026-09-18** : l'entrée « Mise à jour » du menu de la zone de
        /// notification (`tray`) le fait passer à `true`, comme côté Windows.
        manual_update: bool,
        /// Voir `main.rs::App::card_open`.
        card_open: bool,
        /// Icône de zone de notification (StatusNotifierItem/DBus, §17.2 du plan) — voir
        /// `overlay_ui::linux_tray`, équivalent Linux de `main.rs::App::tray`. `None` si la pose a
        /// échoué (pas de bus de session, pas d'hôte SNI — jamais fatal).
        tray: Option<ksni::blocking::Handle<overlay_ui::linux_tray::LinuxTray>>,
        /// Par où les clics du menu du tray arrivent, sondé sans bloquer comme `hotkey_events` —
        /// voir `handle_tray_menu`.
        tray_rx: Option<mpsc::Receiver<overlay_ui::linux_tray::TrayEvent>>,
        /// Référentiel des donjons (noms des runs), publié par le thread Référentiel — lu par la
        /// fenêtre d'historique (`panels::history::HistoryHost`), comme
        /// `main.rs::App::dungeons`.
        dungeons: Arc<ArcSwap<DungeonIndex>>,
        /// Voir `main.rs::App::history` : la fenêtre d'historique ouverte, son état et la base.
        /// `None` tant qu'elle est fermée — la base n'est ouverte que le temps de la fenêtre.
        history: Option<panels::history::HistoryHost>,
        /// `--historique[=onglet]` : à ouvrir dès que la boucle tourne, puis oublié.
        history_on_start: Option<String>,
        /// **Processus d'historique** (`--historique[=onglet]`, 2026-11-27) — voir
        /// `main.rs::App::standalone` : la fenêtre d'historique seule, sans jeu ni overlay (ni
        /// moteur, ni compte, ni icône de notification, ni fenêtre sur le jeu) ; le processus se
        /// termine avec sa fenêtre. Un processus à part plutôt qu'une fenêtre de l'overlay : son
        /// contexte GPU est rendu en entier à la fermeture, et chaque processus garde son budget
        /// mémoire.
        standalone: bool,
    }

    /// Ce qu'il faut savoir pour poser une fenêtre `Combat` — voir
    /// `main.rs::CombatAnchor`, même type et même rôle : traduire le rectangle de fenêtre de jeu
    /// de CETTE plateforme dans le vocabulaire d'`overlay_ui::combat_placement`, qui fait le
    /// calcul (bord vertical, hauteur, bornage, aimantation) pour les deux hôtes.
    #[derive(Debug, Clone, Copy)]
    struct CombatAnchor {
        on_right: bool,
        offset: Option<i32>,
        scale: f64,
    }

    impl Default for CombatAnchor {
        fn default() -> Self {
            Self {
                on_right: false,
                offset: None,
                scale: 1.0,
            }
        }
    }

    impl CombatAnchor {
        fn new(on_right: bool, offset: Option<i32>, scale: f64) -> Self {
            Self {
                on_right,
                offset,
                scale,
            }
        }

        /// `rect.top`/`rect.height` — la fenêtre de jeu ENTIÈRE, le repère sur lequel ce panneau
        /// est centré depuis l'origine (voir `main.rs::CombatAnchor::geometry`).
        fn geometry(
            self,
            rect: GameRect,
            overlay_width: i32,
            overlay_height: i32,
        ) -> (combat_placement::ClientArea, combat_placement::Panel) {
            (
                combat_placement::ClientArea {
                    left: rect.left,
                    top: rect.top,
                    width: rect.width,
                    height: rect.height,
                },
                combat_placement::Panel::new(overlay_width, overlay_height, self.scale),
            )
        }
    }

    /// Un glissement du panneau Combat en cours — voir `main.rs::CombatDragState`, même rôle et
    /// même raison d'être en une seule dimension.
    #[derive(Debug, Clone, Copy)]
    struct CombatDragState {
        window: WindowId,
        grab_y: i32,
    }

    /// `main.rs::RecapAnchor`, même type et même rôle : traduire le rectangle de fenêtre de jeu
    /// de CETTE plateforme dans le vocabulaire d'`overlay_ui::recap_placement`, qui fait le
    /// calcul pour les deux.
    #[derive(Debug, Clone, Copy)]
    struct RecapAnchor {
        offset: Option<(i32, i32)>,
        scale: f64,
    }

    impl Default for RecapAnchor {
        fn default() -> Self {
            Self {
                offset: None,
                scale: 1.0,
            }
        }
    }

    impl RecapAnchor {
        fn new(offset: Option<(i32, i32)>, scale: f64) -> Self {
            Self { offset, scale }
        }

        fn geometry(
            self,
            rect: GameRect,
            overlay_width: i32,
            overlay_height: i32,
        ) -> (recap_placement::ClientArea, recap_placement::Band) {
            (
                recap_placement::ClientArea {
                    left: rect.left,
                    top: rect.client_top,
                    width: rect.width,
                    height: rect.top + rect.height - rect.client_top,
                },
                recap_placement::Band::new(overlay_width, overlay_height, self.scale),
            )
        }
    }

    /// Où poser les deux fenêtres qui se placent librement dans le jeu — le bouton œil et le
    /// bandeau Suivi — voir `main.rs::FreeAnchor`, même rôle.
    #[derive(Debug, Clone, Copy)]
    struct FreeAnchor {
        click_through_offset: Option<(i32, i32)>,
        click_through_hovered: bool,
        watchlist_offset: Option<(i32, i32)>,
        watchlist_state: watchlist_placement::StripState,
        quest_offset: Option<(i32, i32)>,
        scale: f64,
    }

    impl Default for FreeAnchor {
        fn default() -> Self {
            Self {
                click_through_offset: None,
                click_through_hovered: false,
                watchlist_offset: None,
                quest_offset: None,
                watchlist_state: watchlist_placement::StripState {
                    tracking_enabled: true,
                    ..Default::default()
                },
                scale: 1.0,
            }
        }
    }

    impl FreeAnchor {
        /// Les réglages propres à CETTE fenêtre, par-dessus ceux de l'application : son
        /// échelle, le survol du bouton œil, l'état du bandeau à sa dernière frame.
        fn for_window(mut self, overlay: &OverlayWindow) -> Self {
            self.scale = overlay.window.scale_factor();
            self.click_through_hovered = overlay.click_through_hovered;
            if let Some(state) = overlay.watchlist_state {
                self.watchlist_state = state;
            }
            self
        }
    }

    /// La zone cliente du jeu dans le vocabulaire des modules de placement — voir
    /// `RecapAnchor::geometry`.
    fn client_area(rect: GameRect) -> recap_placement::ClientArea {
        RecapAnchor::default().geometry(rect, 0, 0).0
    }

    /// Voir `main.rs::click_through_window`.
    fn click_through_window(
        offset: Option<(i32, i32)>,
        hovered: bool,
        client: recap_placement::ClientArea,
        scale: f64,
    ) -> click_through_placement::TipWindow {
        let physical = |v: egui::Vec2| {
            (
                (v.x as f64 * scale).round() as i32,
                (v.y as f64 * scale).round() as i32,
            )
        };
        let size = physical(click_through::SECTION_SIZE);
        let base = click_through_placement::window_position(offset, client, size);
        if hovered {
            click_through_placement::tip_window(
                base,
                size,
                physical(click_through::TIP_RESERVE),
                client,
            )
        } else {
            click_through_placement::TipWindow {
                position: base,
                size,
                button_origin: (0, 0),
                above: false,
            }
        }
    }

    /// Un glissement de la bande Récap en cours — voir `main.rs::RecapDragState`, même rôle et
    /// même raison : le geste se raconte en positions, jamais en écarts cumulés.
    #[derive(Debug, Clone, Copy)]
    struct RecapDragState {
        /// La fenêtre `Recap` saisie.
        window: WindowId,
        /// Position de saisie DANS la fenêtre, en pixels physiques.
        grab: (i32, i32),
    }

    struct AppState {
        log_path: PathBuf,
        /// Voir `App::combat_always_visible` — lu de la config au démarrage (`run`).
        combat_always_visible: bool,
        /// Voir `App::combat_on_right` — même provenance.
        combat_on_right: bool,
        /// Voir `App::combat_position_y` — relue de la config au démarrage.
        combat_position_y: Option<i32>,
        /// Voir `App::combat_locked` — relu de la config au démarrage.
        combat_locked: bool,
        /// Le panneau Combat est-il réduit ? — sa flèche de repli (`config::OverlayConfig::combat_collapsed`).
        combat_collapsed: bool,
        /// Voir `App::turn_notification` — même provenance.
        turn_notification: bool,
        /// Le son de la notification de tour coupé (`config::OverlayConfig::
        /// turn_notification_muted`) — persisté, sans effet tant que la notification elle-même
        /// n'existe pas sous X11.
        turn_notification_muted: bool,
        /// Voir `App::features` — lus de la config au démarrage (`run`).
        features: FeatureToggles,
        /// Voir `App::alert_mutes` — lues de la config au démarrage (`run`).
        alert_mutes: AlertMutes,
        /// Voir `App::alert_volumes` — lus de la config au démarrage (`run`).
        alert_volumes: overlay_ui::alert_sound::AlertVolumes,
        /// Réglages de la carte d'alerte de chat en vigueur — voir `main.rs::App::chat_toast`.
        chat_toast: chat_tab::ChatToastSettings,
        /// Réglages de la carte de décompte à zéro en vigueur — voir
        /// `main.rs::App::countdown_toast`.
        countdown_toast: suivi_tab::CountdownToastSettings,
        /// Voir `App::completion` — lus de la config au démarrage.
        completion: suivi_tab::CompletionSettings,
        /// Voir `App::completions_rx` — le canal créé par `run`, avant le thread Engine.
        completions_rx: mpsc::Receiver<WatchlistCompleted>,
        /// Voir `App::watchlist_definitions_rx` — même origine.
        watchlist_definitions_rx: mpsc::Receiver<WatchlistDefinitions>,
        /// Voir `App::watchlist_groups` — lus de la config au démarrage.
        watchlist_groups: config::WatchlistGroupsConfig,
        /// Voir `App::suivi_groups_enabled` — lue de la config au démarrage.
        suivi_groups_enabled: bool,
        /// La case « Activer la prise en compte des invendus de l'hôtel de vente » EN VIGUEUR —
        /// voir `config::OverlayConfig::suivi_track_hdv_retrievals`.
        suivi_track_hdv_retrievals: bool,
        /// La session du Récap relue du disque — voir `main.rs::AppState::recap_session`.
        recap_session: RecapSession,
        /// La position de la bande Récap relue de la config — voir `App::recap_position`.
        recap_position: Option<(i32, i32)>,
        /// La position du bouton œil relue de la config — voir `App::click_through_position`.
        click_through_position: Option<(i32, i32)>,
        /// Voir `App::quest`.
        quest: QuestRuntime,
        /// La position et l'orientation du bandeau Suivi relues de la config — voir
        /// `App::watchlist_position`, `App::watchlist_vertical`.
        watchlist_position: Option<(i32, i32)>,
        watchlist_vertical: bool,
        /// Le verrou de la bande Récap relu de la config — voir `App::recap_locked`.
        recap_locked: bool,
        /// Raccourcis EFFECTIFS au démarrage — défauts, ou personnalisation lue de `config.toml`.
        /// Même provenance que `combat_always_visible`.
        shortcuts: ShortcutBindings,
        snapshot: Arc<ArcSwap<SessionSnapshot>>,
        watchlist: Arc<ArcSwap<Vec<WatchlistEntry>>>,
        watchlist_toast: Arc<ArcSwap<Option<WatchlistToast>>>,
        catalog: Arc<ArcSwap<CatalogIndex>>,
        /// Voir `App::dungeons`.
        dungeons: Arc<ArcSwap<DungeonIndex>>,
        remote_icons: RemoteIconStore,
        startup: Arc<StartupProgress>,
        update_status: Arc<ArcSwap<UpdateStatus>>,
        update_command_tx: mpsc::Sender<UpdateCommand>,
        auto_update: bool,
        /// Voir `main.rs::App::verbose_log`.
        verbose_log: bool,
        alert_profile: SharedAlertProfile,
        chat_filters: SharedChatFilters,
        roster_draft: SharedRosterDraft,
        game_servers: Arc<ArcSwap<GameServers>>,
        game_window: GameWindowTracker,
        /// Canal vers le thread Engine (2026-09-08, §9 du plan) — voir
        /// `engine_thread::EngineCommand::ChangeLogPath`.
        settings_tx: mpsc::Sender<EngineCommand>,
    }

    impl App {
        fn new(state: AppState) -> Self {
            let AppState {
                log_path,
                combat_always_visible,
                combat_on_right,
                combat_position_y,
                combat_locked,
                combat_collapsed,
                turn_notification,
                turn_notification_muted,
                features,
                alert_mutes,
                alert_volumes,
                chat_toast,
                countdown_toast,
                completion,
                completions_rx,
                watchlist_definitions_rx,
                watchlist_groups,
                suivi_groups_enabled,
                suivi_track_hdv_retrievals,
                recap_session,
                recap_position,
                click_through_position,
                quest,
                watchlist_position,
                watchlist_vertical,
                recap_locked,
                shortcuts,
                snapshot,
                watchlist,
                watchlist_toast,
                catalog,
                dungeons,
                remote_icons,
                startup,
                update_status,
                update_command_tx,
                auto_update,
                verbose_log,
                alert_profile,
                chat_filters,
                roster_draft,
                game_servers,
                game_window,
                settings_tx,
            } = state;

            let hotkeys = ShortcutRegistry::new(&ShortcutAction::LINUX_SUPPORTED, shortcuts);

            Self {
                windows: HashMap::new(),
                hotkeys,
                hotkey_events: GlobalHotKeyEvent::receiver(),
                watchlist_selection: panels::watchlist::WatchlistSelection::default(),
                watchlist_completions: Default::default(),
                completions_rx,
                watchlist_definitions_rx,
                watchlist_groups,
                suivi_groups_enabled,
                suivi_track_hdv_retrievals,
                watchlist_counter_edit: None,
                interactive: true,
                snapshot,
                watchlist,
                watchlist_toast,
                catalog,
                remote_icons,
                startup,
                update_status,
                update_command_tx,
                auto_update,
                verbose_log,
                alert_profile,
                chat_filters,
                roster_draft,
                game_servers,
                settings_tx,
                log_path,
                combat_always_visible,
                combat_on_right,
                combat_position_y,
                combat_locked,
                combat_collapsed,
                turn_notification,
                turn_notification_muted,
                features,
                alert_mutes,
                alert_volumes,
                chat_toast,
                countdown_toast,
                completion,
                game_window,
                game_was_present: false,
                recap_session,
                recap_position,
                recap_locked,
                recap_drag: None,
                click_through_position,
                click_through_drag: None,
                quest,
                quest_drag: None,
                watchlist_position,
                watchlist_vertical,
                watchlist_drag: None,
                combat_drag: None,
                banner_printed: false,
                pending_dialog: None,
                pending_recipe: None,
                manual_update: false,
                card_open: false,
                tray: None,
                tray_rx: None,
                dungeons,
                history: None,
                history_on_start: None,
                standalone: false,
            }
        }

        /// **Installe la mise à jour prête et relance** — appelé à chaque tick d'`about_to_wait`, AVANT
        /// tout le reste. Le thread de mise à jour s'arrête à `ReadyToInstall` (exe vérifié sur le
        /// disque, voir `background::spawn_update_thread`) : le remplacement de l'exe courant et la
        /// relance doivent précéder `event_loop.exit()`, que seul ce thread peut appeler. À ce moment,
        /// `StartupProgress::is_update_blocking` est levé depuis le début du téléchargement : seule la
        /// fenêtre de connexion existe (voir `sync_session_windows`), aucun overlay de jeu n'est
        /// interrompu. Un échec de remplacement (antivirus, dossier protégé) repasse en `Failed` et
        /// rend la main : l'overlay continue avec sa version, ou reste sur « Mise à jour requise » si
        /// elle était obligatoire.
        fn install_update_if_ready(&mut self, event_loop: &ActiveEventLoop) {
            let status = self.update_status.load();
            let UpdateStatus::ReadyToInstall {
                version,
                staged,
                mandatory,
            } = &**status
            else {
                return;
            };
            tracing::info!(
                "[mise à jour] installation de {} depuis {} — l'overlay va se relancer.",
                version,
                staged.display()
            );
            self.update_status.store(Arc::new(UpdateStatus::Installing {
                version: version.clone(),
            }));
            match update_apply::install_and_relaunch(staged, build_info::VERSION) {
                Ok(()) => {
                    logging::log_session_end(&format!(
                        "mise à jour {} → {version}",
                        build_info::VERSION
                    ));
                    event_loop.exit();
                }
                Err(err) => {
                    tracing::warn!("[mise à jour] installation impossible : {err}");
                    self.update_status.store(Arc::new(UpdateStatus::Failed {
                        headline: "Installation impossible".to_string(),
                        detail: err.to_string(),
                        mandatory: *mandatory,
                    }));
                    self.startup.set_update_blocking(*mandatory);
                    if !*mandatory {
                        self.startup.mark_update_resolved();
                    }
                    self.request_all_redraw();
                }
            }
        }

        /// « Mettre à jour vers X » confirmé dans la fenêtre Options (`OptionsModalAction::InstallUpdate`)
        /// : la fenêtre se ferme, le démarrage repasse en « mise à jour en cours » (ce qui ferme les
        /// overlays de jeu et ramène la fenêtre de connexion sur son écran de chargement au prochain
        /// tick, voir `sync_session_windows`), et le thread de mise à jour télécharge. L'installation
        /// suit dans `install_update_if_ready`.
        /// Redessine toutes les fenêtres — un état partagé vient de changer hors d'un événement.
        fn request_all_redraw(&self) {
            for overlay in self.windows.values() {
                overlay.window.request_redraw();
            }
        }

        fn request_update_install(&mut self, options_window_id: WindowId) {
            tracing::info!(">>> Mise à jour demandée (fenêtre Options).");
            self.startup.set_update_blocking(true);
            let _ = self.update_command_tx.send(UpdateCommand::Download);
            self.close_options_modal(options_window_id, "Mise à jour");
        }

        /// Voir `main.rs::App::session_ready` : chargements initiaux terminés.
        fn session_ready(&self) -> bool {
            self.startup.is_complete()
        }

        /// Voir `main.rs::App::sync_session_windows` — même logique : la Carte pendant le
        /// démarrage, puis seulement pour l'écran de mise à jour ou un volet.
        fn sync_session_windows(&mut self, event_loop: &ActiveEventLoop) {
            let loading = !self.startup.is_complete();
            let wanted = loading || self.manual_update || self.card_open;
            let has_login = self.windows.values().any(|w| w.kind == OverlayKind::Login);
            if wanted && !has_login {
                self.create_login_window(event_loop);
            } else if !wanted && has_login {
                self.windows.retain(|_, w| w.kind != OverlayKind::Login);
                tracing::info!(
                    "[démarrage] chargements terminés — Carte fermée, overlays de jeu activés."
                );
            }
            let manual_update = self.manual_update;
            for overlay in self.windows.values_mut() {
                if let Some(state) = overlay.login_state.as_mut() {
                    if state.loading != loading {
                        state.loading = loading;
                        overlay.window.request_redraw();
                    }
                    if state.manual_update != manual_update {
                        state.manual_update = manual_update;
                        overlay.window.request_redraw();
                    }
                }
            }
        }

        /// Pose l'icône de zone de notification — voir `overlay_ui::linux_tray::install_tray`,
        /// équivalent Linux de `main.rs::App::install_tray`. Appelée une seule fois, au premier
        /// `resumed()`.
        fn install_tray(&mut self) {
            if self.tray.is_some() {
                return;
            }
            if let Some((handle, rx)) = overlay_ui::linux_tray::install_tray() {
                self.tray = Some(handle);
                self.tray_rx = Some(rx);
            }
        }

        /// Voir `main.rs::App::open_manual_update_window` — même geste, déclenché ici par
        /// l'entrée « Mise à jour » du menu de la zone de notification.
        fn open_manual_update_window(&mut self, event_loop: &ActiveEventLoop) {
            tracing::info!(">>> Recherche de mise à jour (zone de notification).");
            self.manual_update = true;
            let _ = self.update_command_tx.send(UpdateCommand::Check {
                install_if_available: false,
            });
            self.sync_session_windows(event_loop);
            let floor = std::time::Instant::now() + panels::login::UPDATE_CHECK_FLOOR;
            if let Some(overlay) = self
                .windows
                .values_mut()
                .find(|w| w.kind == OverlayKind::Login)
            {
                if let Some(state) = overlay.login_state.as_mut() {
                    state.panel = panels::login::CardPanel::None;
                    state.update = UpdateStatus::Checking;
                    state.check_floor_until = Some(floor);
                }
                overlay.window.focus_window();
            }
        }

        /// Voir `main.rs::App::open_settings_card`.
        fn open_settings_card(&mut self, event_loop: &ActiveEventLoop) {
            tracing::info!(">>> Paramètres (zone de notification).");
            self.card_open = true;
            self.sync_session_windows(event_loop);
            self.focus_card(panels::login::CardPanel::Settings);
        }

        /// Voir `main.rs::App::open_about` — en jeu, la fenêtre Options sur À propos ; hors jeu,
        /// la Carte sur son écran À propos.
        fn open_about(&mut self, event_loop: &ActiveEventLoop) {
            let in_game = self.session_ready()
                && self.windows.values().any(|w| {
                    !w.is_detached()
                        && matches!(
                            w.kind,
                            OverlayKind::Combat | OverlayKind::Watchlist | OverlayKind::Recap
                        )
                });
            if in_game {
                tracing::info!(">>> À propos (zone de notification) — fenêtre Options.");
                if let Some(options) = self
                    .windows
                    .values_mut()
                    .find(|w| w.kind == OverlayKind::Options)
                {
                    if let Some(state) = options.options_state.as_mut() {
                        state.tab = options_modal::OptionsTab::APropos;
                    }
                    options.window.focus_window();
                } else {
                    self.open_options_modal(event_loop, None, options_modal::OptionsTab::APropos);
                }
            } else {
                tracing::info!(">>> À propos (zone de notification) — fenêtre de l'overlay.");
                self.card_open = true;
                self.sync_session_windows(event_loop);
                self.focus_card(panels::login::CardPanel::About);
            }
        }

        /// Voir `main.rs::App::focus_card`.
        fn focus_card(&mut self, panel: panels::login::CardPanel) {
            if let Some(overlay) = self
                .windows
                .values_mut()
                .find(|w| w.kind == OverlayKind::Login)
            {
                if let Some(state) = overlay.login_state.as_mut() {
                    state.panel = panel;
                    state.settings_inputs = None;
                }
                overlay.window.focus_window();
            }
        }

        /// Voir `main.rs::App::close_card`.
        fn close_card(&mut self) {
            self.card_open = false;
            if self.startup.is_complete() && !self.manual_update {
                self.windows.retain(|_, w| w.kind != OverlayKind::Login);
            }
        }

        /// Sonde `tray_rx` sans bloquer, comme `hotkey_events` — voir `about_to_wait`. Même
        /// routage que `main.rs::App::handle_tray_menu`.
        fn handle_tray_menu(&mut self, event_loop: &ActiveEventLoop) {
            let Some(rx) = &self.tray_rx else {
                return;
            };
            // Vidé dans un vecteur d'abord : `rx` emprunte `self.tray_rx`, et les branches
            // ci-dessous ont besoin d'un `&mut self` (voir `open_options_modal` et consorts).
            let events: Vec<_> = rx.try_iter().collect();
            for event in events {
                match event {
                    overlay_ui::linux_tray::TrayEvent::Settings => {
                        self.open_settings_card(event_loop);
                    }
                    overlay_ui::linux_tray::TrayEvent::History => {
                        launch_history_process("zone de notification")
                    }
                    overlay_ui::linux_tray::TrayEvent::ManualUpdate => {
                        self.open_manual_update_window(event_loop);
                    }
                    overlay_ui::linux_tray::TrayEvent::About => {
                        self.open_about(event_loop);
                    }
                    overlay_ui::linux_tray::TrayEvent::Quit => {
                        logging::log_session_end("Quitter (zone de notification)");
                        event_loop.exit();
                    }
                }
            }
        }

        /// Voir `main.rs::App::close_manual_update_window` — « Fermer » / « Plus tard » de l'écran
        /// de mise à jour.
        fn close_manual_update_window(&mut self, event_loop: &ActiveEventLoop) {
            if !self.manual_update {
                return;
            }
            tracing::info!("[mise à jour] écran de mise à jour refermé.");
            self.manual_update = false;
            self.sync_session_windows(event_loop);
        }

        /// Voir `main.rs::App::create_login_window` — fenêtre X11 ORDINAIRE (pas de type
        /// `Utility`, contrairement aux overlays) : barre des tâches, bascule de fenêtres, focus,
        /// z-order normal, centrée sur l'écran principal, sans décorations (la carte peint son
        /// bord et se déplace par sa bannière). Icône de fenêtre = logo du site.
        fn create_login_window(&mut self, event_loop: &ActiveEventLoop) {
            let (rgba, width, height) = ui_icons::app_logo_rgba();
            let icon = match Icon::from_rgba(rgba, width, height) {
                Ok(icon) => Some(icon),
                Err(err) => {
                    tracing::warn!("[connexion] icône de fenêtre refusée : {err}");
                    None
                }
            };
            let attrs = WindowAttributes::default()
                .with_title("Wakfu Companion Overlay")
                .with_inner_size(winit::dpi::LogicalSize::new(
                    login::WINDOW_WIDTH as f64,
                    login::INITIAL_HEIGHT as f64,
                ))
                .with_transparent(true)
                .with_decorations(false)
                .with_window_level(WindowLevel::Normal)
                .with_resizable(false)
                .with_visible(true)
                .with_window_icon(icon);
            let window = event_loop
                .create_window(attrs)
                .expect("création de la fenêtre de connexion");
            let window = Arc::new(window);
            if let Err(err) = window.set_cursor_hittest(true) {
                tracing::warn!("set_cursor_hittest a échoué à la création : {err}");
            }

            let gpu = pollster::block_on(init_gpu(Arc::clone(&window)));
            let portraits = PortraitAtlas::load(&gpu.egui_ctx);
            let combat_frame = CombatFrame::load(&gpu.egui_ctx);
            let icons = UiIcons::load(&gpu.egui_ctx);

            Self::center_on_primary_monitor(event_loop, &window);
            window.focus_window();

            let overlay = OverlayWindow {
                window,
                gpu,
                kind: OverlayKind::Login,
                portraits,
                combat_frame,
                icons,
                avatars: None,
                remote_icon_textures: RemoteIconTextures::default(),
                combat_side: CombatSide::default(),
                combat_metric: CombatMetric::default(),
                options_state: None,
                login_state: Some(LoginState::new(std::time::Instant::now())),
                last_login_height: Some(login::INITIAL_HEIGHT),
                game_window: 0,
                game_rect: GameRect {
                    left: 0,
                    top: 0,
                    width: 0,
                    height: 0,
                    client_top: 0,
                },
                character_name: "Connexion".to_string(),
                last_position: None,
                last_watchlist_width: None,
                last_watchlist_height: None,
                watchlist_state: None,
                watchlist_plan: None,
                click_through_hovered: false,
                last_recap_height: None,
                visible: true,
                // Jamais promue : `sync_topmost` l'ignore, elle reste en z-order normal.
                topmost_state: TopmostState::Normal,
                next_redraw_at: None,
            };
            overlay.window.request_redraw();
            tracing::info!("[connexion] fenêtre de connexion ouverte.");
            self.windows.insert(overlay.window.id(), overlay);
        }

        /// Voir `main.rs::App::center_on_primary_monitor`.
        fn center_on_primary_monitor(event_loop: &ActiveEventLoop, window: &Window) {
            let monitor = event_loop
                .primary_monitor()
                .or_else(|| event_loop.available_monitors().next());
            let Some(monitor) = monitor else {
                return;
            };
            let origin = monitor.position();
            let screen = monitor.size();
            let outer = window.outer_size();
            window.set_outer_position(PhysicalPosition::new(
                origin.x + (screen.width as i32 - outer.width as i32) / 2,
                origin.y + (screen.height as i32 - outer.height as i32) / 2,
            ));
        }

        /// Voir `main.rs::App::open_history_window` (2026-11-27) — ouvre la fenêtre d'historique,
        /// ou la ramène au premier plan si elle l'est déjà, sur l'onglet `tab` s'il est donné.
        /// Fenêtre X11 ORDINAIRE comme la Carte (`_NET_WM_WINDOW_TYPE_NORMAL`, jamais `Utility`
        /// comme les overlays de jeu) : barre des tâches, bascule de fenêtres, z-order normal,
        /// sans décorations (sa bannière la déplace, ses bords la retaillent). Taille et position
        /// de la dernière fermeture si elles tombent encore sur un écran
        /// (`overlay_ui::history_placement`), centrée sur l'écran principal sinon.
        ///
        /// Pas de variante invisible ici : l'essai automatique (`--autotest`) n'existe que sous
        /// Windows.
        fn open_history_window(
            &mut self,
            event_loop: &ActiveEventLoop,
            tab: Option<panels::history::HistoryTab>,
        ) {
            if let Some(overlay) = self
                .windows
                .values_mut()
                .find(|w| w.kind == OverlayKind::History)
            {
                if let (Some(tab), Some(host)) = (tab, self.history.as_mut()) {
                    host.state.tab = tab;
                }
                overlay.window.focus_window();
                overlay.window.request_redraw();
                return;
            }
            let screens: Vec<overlay_ui::history_placement::Screen> = event_loop
                .available_monitors()
                .map(|monitor| overlay_ui::history_placement::Screen {
                    x: monitor.position().x,
                    y: monitor.position().y,
                    width: monitor.size().width,
                    height: monitor.size().height,
                })
                .collect();
            let placement = overlay_ui::history_placement::load()
                .filter(|placement| placement.reachable(&screens));
            let (rgba, width, height) = ui_icons::app_logo_rgba();
            let icon = match Icon::from_rgba(rgba, width, height) {
                Ok(icon) => Some(icon),
                Err(err) => {
                    tracing::warn!("[historique] icône de fenêtre refusée : {err}");
                    None
                }
            };
            let attrs = WindowAttributes::default()
                .with_title(panels::history::WINDOW_TITLE)
                .with_inner_size(winit::dpi::LogicalSize::new(
                    HISTORY_WINDOW_SIZE.0,
                    HISTORY_WINDOW_SIZE.1,
                ))
                .with_min_inner_size(winit::dpi::LogicalSize::new(
                    HISTORY_WINDOW_MIN_SIZE.0,
                    HISTORY_WINDOW_MIN_SIZE.1,
                ))
                .with_transparent(true)
                .with_decorations(false)
                .with_window_level(WindowLevel::Normal)
                .with_resizable(true)
                .with_visible(true)
                .with_window_icon(icon)
                .with_x11_window_type(vec![WindowType::Normal]);
            let attrs = match placement {
                Some(placement) => attrs
                    .with_inner_size(winit::dpi::PhysicalSize::new(
                        placement.width,
                        placement.height,
                    ))
                    .with_position(PhysicalPosition::new(placement.x, placement.y)),
                None => attrs,
            };
            let window = match event_loop.create_window(attrs) {
                Ok(window) => Arc::new(window),
                Err(err) => {
                    tracing::warn!("[historique] fenêtre refusée : {err}");
                    return;
                }
            };
            if let Err(err) = window.set_cursor_hittest(true) {
                tracing::warn!("set_cursor_hittest a échoué à la création : {err}");
            }

            let gpu = pollster::block_on(init_gpu(Arc::clone(&window)));
            let portraits = PortraitAtlas::load(&gpu.egui_ctx);
            let combat_frame = CombatFrame::load(&gpu.egui_ctx);
            let icons = UiIcons::load(&gpu.egui_ctx);

            if placement.is_none() {
                Self::center_on_primary_monitor(event_loop, &window);
            }
            window.focus_window();
            self.history = Some(panels::history::HistoryHost::open(
                tab.unwrap_or_default(),
                Arc::clone(&self.dungeons),
            ));

            // Les bustes de classe : le mode « grands portraits » du choix de classe d'un allié.
            let avatars = Some(AvatarAtlas::load(&gpu.egui_ctx));
            let overlay = OverlayWindow {
                window,
                gpu,
                kind: OverlayKind::History,
                portraits,
                combat_frame,
                icons,
                avatars,
                remote_icon_textures: RemoteIconTextures::default(),
                combat_side: CombatSide::default(),
                combat_metric: CombatMetric::default(),
                options_state: None,
                login_state: None,
                last_login_height: None,
                // Aucune fenêtre de jeu derrière (`is_detached`) : `sync_windows` la laisse en
                // place, `sync_topmost` ne la promeut jamais.
                game_window: 0,
                game_rect: GameRect {
                    left: 0,
                    top: 0,
                    width: 0,
                    height: 0,
                    client_top: 0,
                },
                character_name: "Historique".to_string(),
                last_position: None,
                last_watchlist_width: None,
                last_watchlist_height: None,
                watchlist_state: None,
                watchlist_plan: None,
                click_through_hovered: false,
                last_recap_height: None,
                visible: true,
                topmost_state: TopmostState::Normal,
                next_redraw_at: None,
            };
            overlay.window.request_redraw();
            tracing::info!("[historique] fenêtre ouverte.");
            self.windows.insert(overlay.window.id(), overlay);
        }

        /// Voir `main.rs::App::close_history_window` — ferme la fenêtre d'historique, et la base
        /// qu'elle tenait ouverte, après avoir noté sa taille et sa position pour la prochaine
        /// ouverture.
        fn close_history_window(&mut self) {
            if let Some(overlay) = self
                .windows
                .values()
                .find(|w| w.kind == OverlayKind::History)
            {
                if let Ok(position) = overlay.window.outer_position() {
                    let size = overlay.window.inner_size();
                    overlay_ui::history_placement::save(
                        &overlay_ui::history_placement::Placement {
                            x: position.x,
                            y: position.y,
                            width: size.width,
                            height: size.height,
                        },
                    );
                }
            }
            self.windows.retain(|_, w| w.kind != OverlayKind::History);
            self.history = None;
            tracing::info!("[historique] fenêtre fermée.");
        }

        /// Fin de chaque tour de boucle : les redessins dus, puis le prochain réveil — voir
        /// `main.rs::App::drive_redraws`. Ici les redessins passent par `request_redraw()` (le
        /// rendu vit dans `WindowEvent::RedrawRequested`). Seul travail du processus d'historique
        /// (`standalone`), qui n'a ni jeu à suivre ni raccourci à sonder.
        fn drive_redraws(&mut self, event_loop: &ActiveEventLoop) {
            let now = std::time::Instant::now();
            let mut next_wake = now + POLL_INTERVAL;
            for overlay in self.windows.values_mut() {
                if let Some(due) = overlay.next_redraw_at {
                    if due <= now {
                        overlay.next_redraw_at = None;
                        overlay.window.request_redraw();
                    } else {
                        next_wake = next_wake.min(due);
                    }
                }
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(next_wake));
        }

        /// Même politique que `main.rs::App::sync_windows` (voir sa doc) : converge `self.windows`
        /// vers l'état actuel des fenêtres de jeu trouvées — **démarrage fini seulement**.
        fn sync_windows(&mut self, event_loop: &ActiveEventLoop) {
            if !self.session_ready() {
                return;
            }
            let found = self.game_window.scan();
            // Une fenêtre `Combat` créée hors combat naît masquée quand l'option est décochée —
            // voir `sync_panel_visibility`. Lu ici une fois pour toute la passe.
            let snapshot = self.snapshot.load();

            self.windows.retain(|_, overlay| {
                if overlay.kind == OverlayKind::Login || overlay.is_detached() {
                    return true; // n'appartient à aucune fenêtre de jeu
                }
                // **La modale Options suit la même règle depuis le 2026-09-12** : rattachée à la
                // fenêtre de jeu depuis laquelle on l'a ouverte, elle s'en va avec elle. Un écran
                // de réglages qui survivrait au client qu'il configure n'aurait plus de raison
                // d'être à l'écran. Seule exception, ci-dessus : la modale ouverte SANS client à
                // l'écran (`is_detached`), qui n'a aucune fenêtre de jeu derrière laquelle
                // disparaître (voir `main.rs::App::sync_windows`).
                let still_here = found
                    .iter()
                    .any(|(_, info)| info.window == overlay.game_window);
                if !still_here {
                    tracing::info!(
                        "[fenêtre de jeu] {} fermée — son overlay est retiré.",
                        overlay.character_name
                    );
                }
                still_here
            });

            let free = self.free_anchor();
            for (character_name, info) in &found {
                for kind in [
                    OverlayKind::Combat,
                    OverlayKind::Watchlist,
                    OverlayKind::Recap,
                    OverlayKind::ClickThrough,
                    OverlayKind::Quest,
                ] {
                    if let Some(existing) = self
                        .windows
                        .values_mut()
                        .find(|w| w.game_window == info.window && w.kind == kind)
                    {
                        Self::reposition(
                            existing,
                            info.rect,
                            self.combat_on_right,
                            self.combat_position_y,
                            self.recap_position,
                            free,
                        );
                        continue;
                    }
                    let visible = match kind {
                        OverlayKind::Combat => panels::combat::should_show(
                            &snapshot,
                            character_name,
                            self.combat_always_visible,
                            self.features.combat,
                        ),
                        // La bande Récap ne dépend que de sa case — voir `main.rs`, même règle.
                        OverlayKind::Recap => self.features.recap,
                        // Voir `main.rs` : Suivi actif et au moins une quête suivie.
                        OverlayKind::Quest => self.features.suivi && self.quest.has_quests(),
                        _ => true,
                    };
                    let overlay = Self::create_overlay_window(
                        event_loop,
                        kind,
                        info.window,
                        character_name.clone(),
                        info.rect,
                        self.interactive,
                        visible,
                        self.combat_on_right,
                        self.combat_position_y,
                        self.recap_position,
                        free,
                    );
                    tracing::info!(
                        "[fenêtre de jeu] {character_name} trouvée — overlay {kind:?} créé."
                    );
                    overlay.window.request_redraw();
                    self.windows.insert(overlay.window.id(), overlay);
                }
            }
            // La session du Récap suit ce balayage, et la fermeture du dernier client part au
            // moteur — voir `main.rs::App::sync_windows`.
            let game_present = !found.is_empty();
            self.recap_session.observe(
                game_present,
                &snapshot.totals,
                std::time::SystemTime::now(),
            );
            if self.game_was_present && !game_present {
                let _ = self.settings_tx.send(EngineCommand::GameClosed);
            }
            self.game_was_present = game_present;
        }

        /// Affiche ou masque les fenêtres dont la présence est CONDITIONNELLE — `Combat` (combat
        /// en cours pour SON personnage) et `Recap` (sa case à cocher, 2026-09-16) — même
        /// politique que `main.rs::App::sync_panel_visibility` (masquer plutôt que détruire), les
        /// règles elles-mêmes étant `panels::combat::should_show` et `features.recap`.
        ///
        /// Pas de recréation de surface ici, contrairement à Windows : ce chemin corrige un défaut
        /// propre à DirectComposition (voir `main.rs::sync_topmost`), sans équivalent sous X11.
        fn sync_panel_visibility(&mut self) {
            let snapshot = self.snapshot.load();
            let always = self.combat_always_visible;
            // Voir `main.rs::App::sync_panel_visibility` : même rôle, le détail des combats
            // coupé masque toutes les fenêtres Combat.
            let enabled = self.features.combat;
            let recap_enabled = self.features.recap;
            let quest_enabled = self.features.suivi && self.quest.has_quests();
            for overlay in self.windows.values_mut() {
                let wanted = match overlay.kind {
                    OverlayKind::Combat => panels::combat::should_show(
                        &snapshot,
                        &overlay.character_name,
                        always,
                        enabled,
                    ),
                    OverlayKind::Recap => recap_enabled,
                    OverlayKind::Quest => quest_enabled,
                    _ => continue,
                };
                if wanted == overlay.visible {
                    continue;
                }
                overlay.window.set_visible(wanted);
                overlay.visible = wanted;
                if wanted {
                    overlay.window.request_redraw();
                }
                tracing::info!(
                    "[{}] {} — panneau {}",
                    match overlay.kind {
                        OverlayKind::Recap => "recap",
                        OverlayKind::Quest => "quêtes",
                        _ => "combat",
                    },
                    overlay.character_name,
                    if wanted { "affiché" } else { "masqué" }
                );
            }
        }

        /// Même ancrage que Windows (voir `main.rs::App::anchor_position`) : Combat au bord
        /// gauche — ou DROIT si `combat_on_right` (2026-09-17) — centré verticalement, Suivi au
        /// bord haut centré horizontalement.
        fn anchor_position(
            kind: OverlayKind,
            rect: GameRect,
            overlay_width: i32,
            overlay_height: i32,
            combat: CombatAnchor,
            recap: RecapAnchor,
            // Où poser le bouton œil et le bandeau Suivi — sans objet pour les autres zones.
            free: FreeAnchor,
        ) -> PhysicalPosition<i32> {
            match kind {
                // Combat : bord vertical au choix, centré verticalement tant qu'il n'a pas été
                // déplacé, à sa hauteur ensuite (2026-09-17) — tout le calcul est dans
                // `overlay_ui::combat_placement`, voir `main.rs::App::anchor_position`.
                OverlayKind::Combat => {
                    let (client, panel) = combat.geometry(rect, overlay_width, overlay_height);
                    let (x, y) = combat_placement::window_position(
                        combat.offset,
                        combat.on_right,
                        client,
                        panel,
                    );
                    PhysicalPosition::new(x, y)
                }
                // Suivi : centré en haut du jeu tant que l'utilisateur ne l'a pas déplacé, là où
                // il l'a posé ensuite (2026-09-28) — tout le calcul, extension de survol comprise,
                // est dans `overlay_ui::watchlist_placement`, partagé avec `main.rs`.
                OverlayKind::Watchlist => {
                    let (x, y) = watchlist_placement::plan(
                        free.watchlist_state,
                        free.watchlist_offset,
                        client_area(rect),
                        free.scale,
                    )
                    .position;
                    PhysicalPosition::new(x, y)
                }
                // Récap : sous les boutons du jeu tant que l'utilisateur ne l'a pas déplacée,
                // là où il l'a posée ensuite — tout le calcul est dans
                // `overlay_ui::recap_placement`, voir `main.rs::App::anchor_position`.
                OverlayKind::Recap => {
                    let (client, band) = recap.geometry(rect, overlay_width, overlay_height);
                    let (x, y) = recap_placement::window_position(recap.offset, client, band);
                    PhysicalPosition::new(x, y)
                }
                // La confirmation de remise à zéro couvre la fenêtre de jeu entière — voir
                // `main.rs::App::anchor_position`.
                OverlayKind::ResetConfirm(_) => PhysicalPosition::new(rect.left, rect.top),
                // Le suivi des quêtes, en haut à droite — voir `main.rs::App::anchor_position`.
                OverlayKind::Quest => {
                    let band = quest_placement::band(overlay_width, overlay_height, free.scale);
                    let (x, y) = quest_placement::window_position(
                        free.quest_offset,
                        client_area(rect),
                        band,
                    );
                    PhysicalPosition::new(x, y)
                }
                // Le bouton œil, juste après le bouton Boutique du jeu — voir
                // `main.rs::App::anchor_position`.
                OverlayKind::ClickThrough => {
                    let (x, y) = click_through_window(
                        free.click_through_offset,
                        free.click_through_hovered,
                        client_area(rect),
                        free.scale,
                    )
                    .position;
                    PhysicalPosition::new(x, y)
                }
                // Rattachée à une fenêtre de jeu, la fenêtre Options la couvre entière et voile
                // tout sauf la modale, centrée par le rendu (2026-09-17) — voir
                // `main.rs::App::anchor_position`. Détachée, ce bras n'est pas lu.
                OverlayKind::Options => PhysicalPosition::new(rect.left, rect.top),
                // Créées par `create_login_window` / `open_history_window`, jamais par
                // `create_overlay_window` — exhaustivité seulement.
                OverlayKind::Login | OverlayKind::History => PhysicalPosition::new(0, 0),
            }
        }

        // Neuf paramètres depuis que le panneau Combat se pose à droite et que la bande Récap se
        // déplace (2026-09-17) : ce sont les caractéristiques d'UNE fenêtre à créer, toutes
        // distinctes et toutes obligatoires — voir `main.rs`, même remarque.
        #[allow(clippy::too_many_arguments)]
        fn create_overlay_window(
            event_loop: &ActiveEventLoop,
            kind: OverlayKind,
            game_window: u32,
            character_name: String,
            rect: GameRect,
            interactive: bool,
            visible: bool,
            // `combat_on_right` : voir `anchor_position`.
            combat_on_right: bool,
            // À quelle hauteur poser le panneau Combat (`App::combat_position_y`, 2026-09-17).
            combat_offset: Option<i32>,
            // Où poser la bande Récap (`App::recap_position`) — sans objet pour les autres zones.
            recap_offset: Option<(i32, i32)>,
            // Où poser le bouton œil et le bandeau Suivi (`App::free_anchor`).
            free: FreeAnchor,
        ) -> OverlayWindow {
            let size = match kind {
                OverlayKind::Combat => WINDOW_SIZE,
                // Suivi supposé actif et vide à la création — voir `main.rs`, même repli.
                OverlayKind::Watchlist => {
                    watchlist_placement::plan(
                        free.watchlist_state,
                        free.watchlist_offset,
                        client_area(rect),
                        free.scale,
                    )
                    .size
                }
                // Rattachée à une fenêtre de jeu : SA taille, pour que le voile la couvre en
                // entier (2026-09-17, voir `RenderContent::veiled` et `main.rs`). Détachée :
                // celle de la modale seule, sans voile.
                OverlayKind::Options if game_window != 0 => (rect.width as f64, rect.height as f64),
                OverlayKind::Options => (
                    options_modal::WINDOW_SIZE.0 as f64,
                    options_modal::WINDOW_SIZE.1 as f64,
                ),
                // Récap : largeur fixe, hauteur pilotée par le contenu dès la première frame —
                // voir `main.rs`, même mécanique.
                OverlayKind::Recap => (
                    panels::recap::WIDTH as f64,
                    panels::recap::HEIGHT as f64
                        + render_content::RECAP_TOOLTIP_RESERVE as f64
                        + render_content::RECAP_ACTIONS_RESERVE as f64,
                ),
                // La taille de la fenêtre de jeu, pour que le voile la couvre — voir `main.rs`.
                OverlayKind::ResetConfirm(_) => (rect.width as f64, rect.height as f64),
                // Jamais créée par ce binaire (voir la doc de module) — exhaustivité seulement.
                OverlayKind::Login => (
                    panels::login::WINDOW_WIDTH as f64,
                    panels::login::INITIAL_HEIGHT as f64,
                ),
                // Créée par `open_history_window`, jamais par ici — exhaustivité seulement.
                OverlayKind::History => HISTORY_WINDOW_SIZE,
                // Exactement le bouton et son fond de section — voir `main.rs`, même raison.
                OverlayKind::ClickThrough => (
                    click_through::SECTION_SIZE.x as f64,
                    click_through::SECTION_SIZE.y as f64,
                ),
                // Largeur fixe ; la hauteur suit le contenu — voir `main.rs`.
                OverlayKind::Quest => (
                    panels::quest_overlay::WIDTH as f64,
                    panels::quest_overlay::INITIAL_HEIGHT as f64,
                ),
            };
            // Une fenêtre qui couvre le jeu se mesure en pixels PHYSIQUES, comme le rectangle
            // dont elle vient et la position qu'on lui pose — voir `main.rs`, même raison.
            let covers_game = matches!(kind, OverlayKind::ResetConfirm(_))
                || (kind == OverlayKind::Options && game_window != 0);
            let inner_size: winit::dpi::Size = if covers_game {
                winit::dpi::PhysicalSize::new(size.0, size.1).into()
            } else {
                winit::dpi::LogicalSize::new(size.0, size.1).into()
            };
            let title_suffix = match kind {
                OverlayKind::Combat => "Combat",
                OverlayKind::Watchlist => "Suivi",
                OverlayKind::Recap => "Recap",
                OverlayKind::ResetConfirm(_) => "Confirmation",
                OverlayKind::Options => "Options",
                OverlayKind::Login => "Connexion",
                OverlayKind::History => "Historique",
                OverlayKind::ClickThrough => "Bascule",
                OverlayKind::Quest => "Quêtes",
            };
            let attrs = WindowAttributes::default()
                .with_title(format!(
                    "wakfu-companion-overlay — {character_name} — {title_suffix}"
                ))
                .with_inner_size(inner_size)
                .with_transparent(true)
                .with_decorations(false)
                .with_window_level(WindowLevel::AlwaysOnTop)
                .with_resizable(false)
                // Une fenêtre `Combat` peut naître MASQUÉE (aucun combat en cours, option
                // décochée — voir `sync_panel_visibility`) : demandé dès les attributs plutôt que
                // par un `set_visible(false)` juste après, qui la ferait clignoter à l'écran.
                .with_visible(visible)
                // `_NET_WM_WINDOW_TYPE_UTILITY` (§6.4 du plan) — absent du taskbar/alt-tab, comme
                // `with_skip_taskbar` côté Windows (non applicable ici, propriété EWMH distincte).
                .with_x11_window_type(vec![WindowType::Utility]);

            let window = event_loop
                .create_window(attrs)
                .expect("création de la fenêtre overlay");
            let window = Arc::new(window);

            // Le bouton œil capte toujours les clics — voir `main.rs`, même raison.
            let interactive = interactive || kind == OverlayKind::ClickThrough;
            if let Err(err) = window.set_cursor_hittest(interactive) {
                tracing::warn!("set_cursor_hittest a échoué à la création : {err}");
            }

            let gpu = pollster::block_on(init_gpu(Arc::clone(&window)));
            let portraits = PortraitAtlas::load(&gpu.egui_ctx);
            let combat_frame = CombatFrame::load(&gpu.egui_ctx);
            let icons = UiIcons::load(&gpu.egui_ctx);
            // Payés seulement là où ils servent — voir le champ `avatars` d'`OverlayWindow`.
            let avatars = (kind == OverlayKind::Options).then(|| AvatarAtlas::load(&gpu.egui_ctx));

            let outer = window.outer_size();
            let position = Self::anchor_position(
                kind,
                rect,
                outer.width as i32,
                outer.height as i32,
                CombatAnchor::new(combat_on_right, combat_offset, window.scale_factor()),
                RecapAnchor::new(recap_offset, window.scale_factor()),
                FreeAnchor {
                    scale: window.scale_factor(),
                    ..free
                },
            );
            window.set_outer_position(position);

            OverlayWindow {
                window,
                gpu,
                kind,
                portraits,
                combat_frame,
                icons,
                avatars,
                remote_icon_textures: RemoteIconTextures::default(),
                combat_side: CombatSide::default(),
                combat_metric: CombatMetric::default(),
                // Renseigné juste après par l'appelant (`open_options_modal`) pour `kind ==
                // Options` — `None` ici pour Combat/Suivi, jamais consulté (voir
                // `RenderContent::options`).
                options_state: (kind == OverlayKind::Options).then(OptionsModalState::default),
                login_state: None,
                last_login_height: None,
                game_window,
                game_rect: rect,
                character_name,
                last_position: Some(position),
                last_watchlist_width: (kind == OverlayKind::Watchlist).then_some(size.0),
                last_watchlist_height: (kind == OverlayKind::Watchlist).then_some(size.1),
                watchlist_state: None,
                watchlist_plan: None,
                click_through_hovered: false,
                last_recap_height: (kind == OverlayKind::Recap).then_some(panels::recap::HEIGHT),
                visible,
                // `WindowLevel::AlwaysOnTop` déjà appliqué ci-dessus à la création — voir la doc
                // de `topmost::decide` pour la suite de la politique.
                topmost_state: TopmostState::Above {
                    pending_demote_since: None,
                },
                next_redraw_at: None,
            }
        }

        fn reposition(
            overlay: &mut OverlayWindow,
            rect: GameRect,
            combat_on_right: bool,
            combat_offset: Option<i32>,
            recap_offset: Option<(i32, i32)>,
            free: FreeAnchor,
        ) {
            overlay.game_rect = rect;
            let outer = overlay.window.outer_size();
            let scale = overlay.window.scale_factor();
            let desired = Self::anchor_position(
                overlay.kind,
                rect,
                outer.width as i32,
                outer.height as i32,
                CombatAnchor::new(combat_on_right, combat_offset, scale),
                RecapAnchor::new(recap_offset, scale),
                free.for_window(overlay),
            );
            if overlay.last_position != Some(desired) {
                overlay.window.set_outer_position(desired);
                overlay.last_position = Some(desired);
            }
        }

        fn xid_of(window: &Window) -> u32 {
            match window.window_handle().expect("handle de fenêtre").as_raw() {
                // winit (rwh_06, X11) renvoie toujours `Xlib`, jamais `Xcb` — Xlib et XCB parlent
                // au MÊME serveur X et partagent le même espace d'identifiants (XID), voir
                // `spikes/s3-window-linux/src/main.rs` pour la vérification faite dans son code
                // source.
                RawWindowHandle::Xlib(handle) => handle.window as u32,
                other => panic!("handle de fenêtre inattendu sous X11 : {other:?}"),
            }
        }

        /// Redessine la ou les fenêtres du bandeau Suivi — appelé après une bascule venue du
        /// clavier, que rien d'autre ne signale au moteur de rendu.
        fn request_watchlist_redraw(&self) {
            for overlay in self.windows.values() {
                if overlay.kind == OverlayKind::Watchlist {
                    overlay.window.request_redraw();
                }
            }
        }

        /// Voir `main.rs::App::sync_hit_tests` : le clic traverse partout où une fenêtre de jeu
        /// n'a rien peint, sondé à chaque tick sur le curseur d'écran.
        fn sync_hit_tests(&mut self) {
            let cursor = self.game_window.cursor_position();
            for overlay in self.windows.values_mut() {
                if !follows_hit_region(overlay.kind) || !overlay.visible {
                    continue;
                }
                let allowed = self.interactive || overlay.kind == OverlayKind::ClickThrough;
                if sync_hit_test(&mut overlay.gpu, &overlay.window, allowed, cursor) {
                    overlay.window.request_redraw();
                }
            }
        }

        fn toggle_interactive(&mut self) {
            self.interactive = !self.interactive;
            for overlay in self.windows.values() {
                // La fenêtre de connexion n'est pas un overlay : toujours interactive.
                if overlay.kind == OverlayKind::Login {
                    continue;
                }
                // Les fenêtres de jeu suivent ce qu'elles ont peint (`sync_hit_tests`, juste
                // après) ; le bouton œil reste cliquable dans les deux modes — voir `main.rs`.
                if !follows_hit_region(overlay.kind) {
                    if let Err(err) = overlay.window.set_cursor_hittest(self.interactive) {
                        tracing::warn!("set_cursor_hittest a échoué : {err}");
                    }
                }
                overlay.window.request_redraw();
            }
            self.sync_hit_tests();
            tracing::info!(
                ">>> Bascule ({}) : mode = {}",
                self.hotkeys.bindings().label(ShortcutAction::Toggle),
                if self.interactive {
                    "INTERACTIF"
                } else {
                    "CLIC-TRAVERSANT"
                }
            );
        }

        /// Réponse en privé depuis la carte d'alerte de chat — voir `main.rs::whisper_from_toast` :
        /// la fenêtre de jeu active, ou la première trouvée.
        fn whisper_from_toast(&mut self, author: &str) {
            let active = self.game_window.active_window().unwrap_or(0);
            let windows: Vec<u32> = self
                .game_window
                .scan()
                .into_iter()
                .map(|(_, info)| info.window)
                .collect();
            let target = windows
                .iter()
                .copied()
                .find(|key| *key == active)
                .or_else(|| windows.first().copied())
                .map(|xid| xid as usize);
            // Le nom du destinataire est celui d'un TIERS (constat C6 de `docs/analyse-rgpd.md`) :
            // l'action se journalise, pas la personne visée — le nom part en `debug`.
            tracing::info!(">>> Répondre en privé à l'auteur de l'alerte de chat.");
            tracing::debug!(author, ">>> Répondre en privé");
            chat_command::send_whisper(author, target);
        }

        /// `ShortcutAction::InvitePartner` / `ShortcutAction::FollowPartner` : tape `/i "<nom>"` ou
        /// `/fol "<nom>"` dans le chat de la fenêtre de jeu active, en visant le personnage de
        /// l'AUTRE fenêtre — même code que Windows (`chat_command`, dont l'`imp` Linux passe par
        /// XTEST, voir `overlay_platform::linux::keyboard`), seule la façon de nommer la fenêtre
        /// active change (`_NET_ACTIVE_WINDOW` plutôt que `GetForegroundWindow`).
        ///
        /// **Le scan d'ici est dans l'ordre de `_NET_CLIENT_LIST`, c'est-à-dire l'ordre de
        /// CRÉATION** des fenêtres, là où `EnumWindows` (Windows) donne l'ordre de profondeur :
        /// au-delà de deux clients, le partenaire désigné n'est donc pas forcément le même sur les
        /// deux OS. Stable et prévisible dans les deux cas (voir `chat_command`, doc de module),
        /// et sans objet pour le cas visé par la demande — deux clients, un seul autre personnage.
        fn send_partner_command(&mut self, command: ChatCommand) {
            let label = self.hotkeys.bindings().label(match command {
                ChatCommand::Invite => ShortcutAction::InvitePartner,
                ChatCommand::Follow => ShortcutAction::FollowPartner,
            });
            // `None` (aucune fenêtre active connue du WM) ne peut désigner aucune fenêtre de jeu :
            // `partner_character` répondra `NoGameFocused`, exactement comme il se doit.
            let active = self.game_window.active_window().unwrap_or(0);
            let windows: Vec<(String, u32)> = self
                .game_window
                .scan()
                .into_iter()
                .map(|(character, info)| (character, info.window))
                .collect();
            match chat_command::partner_character(&windows, &active) {
                Ok(partner) => {
                    // Nom du partenaire en `debug` seulement — voir la même ligne dans `main.rs`.
                    tracing::info!(">>> {} ({label})", command.label());
                    tracing::debug!(%partner, ">>> {}", command.label());
                    chat_command::send(command, partner);
                }
                Err(err) => tracing::info!(">>> {} ({label}) : {}", command.label(), err.message()),
            }
        }

        /// Une fenêtre de jeu, ou une fenêtre de CE processus (overlays, modale Options…), est-elle
        /// active ? Décide si les raccourcis globaux sont réservés — même règle que
        /// `main.rs::App::game_or_overlay_focused`, voir `shortcuts::FocusGate`. Le `_NET_WM_PID`
        /// couvre toutes les fenêtres winit ; la comparaison aux XID connus reste en filet si le
        /// WM ou la fenêtre ne l'expose pas.
        fn game_or_overlay_focused(&self) -> bool {
            let Some(active) = self.game_window.active_window() else {
                return false;
            };
            self.game_window.window_pid(active) == Some(std::process::id())
                || self
                    .windows
                    .values()
                    .any(|overlay| Self::xid_of(&overlay.window) == active)
                || self.game_window.is_game_window(active)
        }

        /// Même politique focus-aware que Windows (`main.rs::App::sync_topmost`), portée sur
        /// `overlay_platform::linux::topmost::decide` (délai de grâce déjà testé unitairement,
        /// jamais réécrit ici) plutôt que `SetWindowPos`/`GetForegroundWindow` — `_NET_ACTIVE_
        /// WINDOW` (`GameWindowTracker::active_window`) est l'équivalent EWMH de
        /// `GetForegroundWindow`.
        fn sync_topmost(&mut self) {
            let active = self.game_window.active_window();
            let now = std::time::Instant::now();

            // Même correctif que `main.rs::App::sync_topmost` (2026-09-06/07) — voir sa doc :
            // le focus sur N'IMPORTE LEQUEL des overlays d'un personnage (ou le jeu lui-même)
            // rend TOUS les overlays de CE personnage relevant, pas seulement celui cliqué.
            let mut relevant_game_windows: Vec<u32> = Vec::new();
            for overlay in self.windows.values() {
                if overlay.kind == OverlayKind::Login || overlay.is_detached() {
                    continue;
                }
                let this_relevant = active == Some(overlay.game_window)
                    || active == Some(Self::xid_of(&overlay.window));
                if this_relevant && !relevant_game_windows.contains(&overlay.game_window) {
                    relevant_game_windows.push(overlay.game_window);
                }
            }

            for overlay in self.windows.values_mut() {
                // La fenêtre de connexion est une fenêtre ordinaire, jamais promue (2026-09-14).
                if overlay.kind == OverlayKind::Login {
                    continue;
                }
                // **La modale Options participe à ce calcul comme les autres depuis le
                // 2026-09-12** — voir `main.rs::App::sync_topmost` pour le détail : rattachée à
                // une vraie fenêtre de jeu, elle n'a plus besoin d'exception. **Sauf ouverte sans
                // aucun client à l'écran** (`is_detached`, 2026-09-17) : aucun premier plan à
                // suivre, elle reste toujours pertinente — jamais repassée `Normal`.
                let relevant =
                    overlay.is_detached() || relevant_game_windows.contains(&overlay.game_window);
                let (next_state, action) = topmost::decide(overlay.topmost_state, relevant, now);
                overlay.topmost_state = next_state;
                // Même diagnostic que `main.rs::App::sync_topmost` (2026-09-06) : journalise les
                // vraies transitions topmost, pas le sondage — voir sa doc.
                match action {
                    TopmostAction::None => {}
                    TopmostAction::SetAbove => {
                        tracing::info!(
                            "[topmost] {} ({:?}) -> AlwaysOnTop",
                            overlay.character_name,
                            overlay.kind
                        );
                        overlay.window.set_window_level(WindowLevel::AlwaysOnTop);
                        // Même correctif que `main.rs::App::sync_topmost` (2026-09-06) — voir sa
                        // doc : un redessin peut avoir échoué silencieusement (occlusion) pendant
                        // que cette fenêtre était `Normal`, rien ne le rattrapait à la repromotion.
                        overlay.window.request_redraw();
                    }
                    TopmostAction::SetNormal => {
                        tracing::info!(
                            "[topmost] {} ({:?}) -> Normal",
                            overlay.character_name,
                            overlay.kind
                        );
                        overlay.window.set_window_level(WindowLevel::Normal)
                    }
                }
            }
        }

        /// Ouvre la modale Options (2026-09-08, §9 du plan), **rattachée à une fenêtre de jeu**.
        ///
        /// `anchor` est la fenêtre depuis laquelle elle est demandée : le bouton « Options » du
        /// carré de contrôle la donne directement. Le raccourci global n'en a pas — il prend alors
        /// la fenêtre de jeu ACTIVE (`_NET_ACTIVE_WINDOW`), et à défaut le premier overlay connu.
        /// **Aucune fenêtre de jeu du tout** (2026-09-17) : la modale s'ouvre quand même,
        /// détachée — voir `main.rs::App::open_options_modal`.
        ///
        /// Sans effet si une modale est déjà ouverte (une seule à la fois, comme un vrai dialogue
        /// modal) — pas de file d'attente, l'utilisateur referme/valide l'existante avant d'en
        /// rouvrir une.
        ///
        /// `initial_tab` est l'onglet sur lequel la fenêtre s'ouvre — **`Paramètres` pour le
        /// bouton « Options » du bandeau de suivi** (demande utilisateur 2026-09-13 : ce bouton
        /// donne accès au chemin de `wakfu.log`, pas à la composition de la liste suivie, qui a
        /// son propre accès dans ce même bandeau), le défaut d'[`options_modal::OptionsTab`] pour
        /// le raccourci global, qui n'a pas de bandeau particulier à privilégier.
        fn open_options_modal(
            &mut self,
            event_loop: &ActiveEventLoop,
            anchor: Option<(u32, GameRect)>,
            initial_tab: options_modal::OptionsTab,
        ) {
            if self
                .windows
                .values()
                .any(|w| w.kind == OverlayKind::Options)
            {
                return;
            }
            // Démarrage pas fini : la Carte est la seule interface (voir `main.rs`).
            if !self.session_ready() {
                tracing::info!(
                    "[options] démarrage en cours — fenêtre Options pas encore accessible."
                );
                return;
            }
            // Sans ancre explicite (raccourci global), la fenêtre de jeu ACTIVE est la bonne
            // réponse : c'est celle que l'utilisateur regarde au moment où il appuie. Repli sur le
            // premier overlay connu si l'active n'est pas un client Wakfu.
            let anchor = anchor.or_else(|| {
                let active = self.game_window.active_window();
                self.windows
                    .values()
                    .filter(|w| !w.is_detached())
                    .find(|w| Some(w.game_window) == active)
                    .or_else(|| self.windows.values().find(|w| !w.is_detached()))
                    .map(|w| (w.game_window, w.game_rect))
            });
            // **Aucune fenêtre de jeu à l'écran ⇒ la modale s'ouvre quand même, seule**
            // (2026-09-17) — voir `main.rs::App::open_options_modal` : détachée
            // (`OverlayWindow::is_detached`), centrée sur l'écran principal, jamais refermée par
            // `sync_windows`, ni rattachée à un client lancé entre-temps.
            let detached = anchor.is_none();
            let (game_window, rect) = anchor.unwrap_or((
                0,
                GameRect {
                    left: 0,
                    top: 0,
                    width: 0,
                    height: 0,
                    client_top: 0,
                },
            ));
            // Toujours interactive (jamais clic-traversant), quel que soit `self.interactive` —
            // c'est une modale qui doit capter le clavier/la souris pour éditer le chemin, pas un
            // overlay passif d'information comme Combat/Suivi.
            let mut overlay = Self::create_overlay_window(
                event_loop,
                OverlayKind::Options,
                game_window,
                "Options".to_string(),
                rect,
                true,
                // Une fenêtre de réglages qu'on vient d'ouvrir est visible, toujours : seul
                // `Combat` peut naître masqué (voir `sync_panel_visibility`).
                true,
                self.combat_on_right,
                // Sans objet : ni le panneau Combat, ni la bande Récap, ni le bouton œil.
                None,
                None,
                FreeAnchor::default(),
            );
            if detached {
                // Pas de jeu sur lequel s'ancrer : au centre de l'écran principal, et le focus
                // tout de suite — voir `main.rs::App::open_options_modal`.
                Self::center_on_primary_monitor(event_loop, &overlay.window);
                overlay.last_position = None;
                tracing::info!(
                    "[options] aucune fenêtre de jeu à l'écran — fenêtre Options ouverte seule, centrée sur l'écran principal."
                );
            }
            // **Le focus clavier, rattachée ou non** (2026-09-17) — même correctif que
            // `main.rs::App::open_options_modal` (voir sa doc) : sans lui, Échap et Entrée
            // n'atteignaient pas la modale ouverte depuis un bandeau.
            overlay.window.focus_window();
            // **Brouillons** — même logique que `main.rs::open_options_modal` (voir sa doc) :
            // alertes, chat et suivi sont des COPIES des réglages locaux, renvoyées seulement à
            // « Valider ».
            let alerts_snapshot = self.alert_profile.load();
            let (alerts_draft, alerts_availability) = match alerts_snapshot.as_ref() {
                Some(profile) => (Some(profile.clone()), alerts_tab::AlertsAvailability::Ready),
                None => (None, alerts_tab::AlertsAvailability::Loading),
            };
            let chat_snapshot = self.chat_filters.load();
            let (chat_draft, chat_availability) = match chat_snapshot.as_ref() {
                Some(filters) => (
                    Some(chat_tab::ChatDraft {
                        filters: filters.clone(),
                        toast: self.chat_toast,
                    }),
                    chat_tab::ChatAvailability::Ready,
                ),
                None => (None, chat_tab::ChatAvailability::Loading),
            };
            let suivi_snapshot = self.watchlist.load();
            let (suivi_draft, suivi_availability) = (
                Some(suivi_snapshot.as_ref().clone()),
                suivi_tab::SuiviAvailability::Ready,
            );
            // Voir `main.rs::open_options_modal` et `suivi_groups::open_draft`.
            let (suivi_groups, suivi_groups_initial) = suivi_groups::open_draft(
                &self.watchlist_groups,
                self.suivi_groups_enabled,
                suivi_draft.as_deref(),
            );

            // **Le brouillon du roster**, même principe que les alertes et le chat : une copie
            // de ce que le compte porte, prise ici, modifiée librement, renvoyée à « Valider ».
            let roster_snapshot = self.roster_draft.load();
            let (personnages_draft, personnages_availability) = match roster_snapshot.as_ref() {
                Some(roster) => (Some(roster.clone()), PersonnagesAvailability::Ready),
                None => (None, PersonnagesAvailability::Loading),
            };
            // Lu une seule fois par ouverture, jamais à chaque frame : c'est un accès au registre
            // (Windows) ou au disque (Linux), et la case est un brouillon comme les autres — elle ne
            // doit surtout pas se remettre d'aplomb toute seule pendant qu'on la regarde.
            let autostart_actif = overlay_ui::autostart::is_enabled();

            overlay.options_state = Some(OptionsModalState {
                path_input: self.log_path.display().to_string(),
                error: None,
                // Voir la doc de `open_options_modal` : le bouton « Options » du bandeau de
                // suivi demande `Parametres`, le raccourci global le défaut d'`OptionsTab`.
                tab: initial_tab,
                combat_always_visible: self.combat_always_visible,
                combat_on_right: self.combat_on_right,
                turn_notification: self.turn_notification,
                turn_notification_muted: self.turn_notification_muted,
                // Les cases « Activer … » s'ouvrent sur l'état réel — voir `main.rs`. Les deux
                // cases « Couper le son des notifications » aussi.
                features: self.features,
                mutes: self.alert_mutes,
                volumes: self.alert_volumes,
                // La fermeture de la carte de décompte (2026-09-16) — réglage local, la ligne
                // s'ouvre directement sur sa valeur, voir `main.rs`.
                countdown_toast: self.countdown_toast,
                completion: self.completion,
                // La reprise de la session du Récap (2026-09-17), même principe.
                recap_resume: self.recap_session.resume_settings(),
                shortcuts: self.hotkeys.bindings().clone(),
                raccourcis: Default::default(),
                // « Supprimer les données locales » : jamais en cours à l'ouverture, comme les
                // autres confirmations de cette fenêtre.
                pending_purge: false,
                personnages: PersonnagesTabState {
                    // Le compte affiché à l'ouverture est le principal, celui que tout roster a.
                    account: personnages_draft
                        .as_ref()
                        .map(|roster| roster.default_index())
                        .unwrap_or(0),
                    ..Default::default()
                },
                // La section « Mise à jour » lit l'état publié par le thread de mise à jour ; rafraîchi
                // avant chaque rendu (voir `redraw`), posé ici pour la première frame.
                update: (**self.update_status.load()).clone(),
                auto_update: self.auto_update,
                verbose_log: self.verbose_log,
                // **Le démarrage avec l'ordinateur se lit dans le SYSTÈME**, pas dans un champ
                // de l'hôte : c'est le seul réglage de cette fenêtre qu'un autre programme peut
                // avoir changé entre deux ouvertures (réglages du bureau, fichier supprimé à la
                // main). Voir `autostart`, doc de module.
                start_with_os: autostart_actif,
                pending_install: None,
                pending_quit: false,
                pending_restart: false,
                alerts: alerts_tab::AlertsTabState {
                    duration_input: alerts_draft
                        .as_ref()
                        .map(|p| format_alert_duration(p.duration_seconds))
                        .unwrap_or_default(),
                    ..Default::default()
                },
                chat: chat_tab::ChatTabState {
                    duration_input: format_alert_duration(self.chat_toast.duration_seconds),
                    ..Default::default()
                },
                initial: options_modal::OptionsInitial {
                    path: self.log_path.display().to_string(),
                    alerts: alerts_draft.clone(),
                    suivi: suivi_draft.clone(),
                    suivi_groups: suivi_groups_initial,
                    suivi_groups_enabled: self.suivi_groups_enabled,
                    suivi_track_hdv_retrievals: self.suivi_track_hdv_retrievals,
                    quests: self.quest.host.tracking.clone(),
                    chat: chat_draft.clone(),
                    personnages: personnages_draft.clone(),
                    combat_always_visible: self.combat_always_visible,
                    combat_on_right: self.combat_on_right,
                    turn_notification: self.turn_notification,
                    turn_notification_muted: self.turn_notification_muted,
                    features: self.features,
                    mutes: self.alert_mutes,
                    volumes: self.alert_volumes,
                    countdown_toast: self.countdown_toast,
                    completion: self.completion,
                    recap_resume: self.recap_session.resume_settings(),
                    shortcuts: self.hotkeys.bindings().clone(),
                    auto_update: self.auto_update,
                    verbose_log: self.verbose_log,
                    start_with_os: autostart_actif,
                },
                pending_close: false,
                alerts_draft,
                alerts_availability,
                chat_draft,
                chat_availability,
                personnages_draft,
                personnages_availability,
                suivi: suivi_tab::SuiviTabState {
                    duration_input: format_alert_duration(self.countdown_toast.duration_seconds),
                    ..Default::default()
                },
                suivi_draft,
                suivi_availability,
                suivi_groups,
                suivi_groups_enabled: self.suivi_groups_enabled,
                suivi_track_hdv_retrievals: self.suivi_track_hdv_retrievals,
                quest_draft: self.quest.host.tracking.clone(),
                quest_characters: overlay_ui::quest_host::all_characters(
                    (**self.roster_draft.load()).as_ref(),
                )
                .into_iter()
                .map(|character| character.0)
                .collect(),
            });
            overlay.window.request_redraw();
            self.windows.insert(overlay.window.id(), overlay);
            // Voir `main.rs::open_options_modal` : XGrabKey intercepterait sinon la frappe que
            // l'onglet « Raccourcis » essaie justement de capturer.
            self.hotkeys.suspend();
            tracing::info!("[options] modale ouverte — raccourcis globaux suspendus.");
        }

        /// Voir `main.rs::commit_chat`.
        fn commit_chat(&mut self, options_window_id: WindowId) -> bool {
            let Some(draft) = self
                .windows
                .get(&options_window_id)
                .and_then(|overlay| overlay.options_state.as_ref())
                .and_then(|state| state.chat_draft.clone())
            else {
                return false;
            };
            let toast_changed = draft.toast != self.chat_toast;
            if toast_changed {
                self.chat_toast = draft.toast;
                let _ = self
                    .settings_tx
                    .send(EngineCommand::SetChatToast(draft.toast));
            }
            let reference = self.chat_filters.load();
            if reference.as_ref().as_ref() == Some(&draft.filters) {
                return toast_changed;
            }
            // Appliqué et enregistré par le thread Engine (`local-settings.json`).
            let _ = self
                .settings_tx
                .send(EngineCommand::SetChatFilters(draft.filters));
            toast_changed
        }

        /// Voir `main.rs::commit_alerts`.
        /// Voir `main.rs::commit_personnages`.
        fn commit_personnages(&mut self, options_window_id: WindowId) {
            let Some(roster) = self
                .windows
                .get(&options_window_id)
                .and_then(|overlay| overlay.options_state.as_ref())
                .and_then(|state| state.personnages_draft.clone())
            else {
                return;
            };
            let reference = self.roster_draft.load();
            if reference.as_ref().as_ref() == Some(&roster) {
                return;
            }
            // Appliqué et enregistré par le thread Engine (`local-settings.json`).
            let _ = self.settings_tx.send(EngineCommand::SetRoster(roster));
        }

        fn commit_alerts(&mut self, options_window_id: WindowId) {
            let Some(draft) = self
                .windows
                .get(&options_window_id)
                .and_then(|overlay| overlay.options_state.as_ref())
                .and_then(|state| state.alerts_draft.clone())
            else {
                return;
            };
            let connu = self.alert_profile.load();
            if connu.as_ref().as_ref() == Some(&draft) {
                return;
            }
            let _ = self.settings_tx.send(EngineCommand::SetAlertProfile(draft));
        }

        /// Voir `main.rs::commit_suivi`.
        fn commit_suivi(&mut self, options_window_id: WindowId) {
            let Some(state) = self
                .windows
                .get(&options_window_id)
                .and_then(|overlay| overlay.options_state.as_ref())
            else {
                return;
            };
            let Some(draft) = state.suivi_draft.clone() else {
                return;
            };
            let retirees = state.suivi.retirees.clone();
            let plan = suivi_groups::plan_commit(
                &self.watchlist_groups,
                self.suivi_groups_enabled,
                &state.suivi_groups,
                &draft,
                &retirees,
                state.suivi_groups_enabled,
                &state.initial.suivi_groups.0,
            );
            tracing::info!(
                entry_count = draft.len(),
                removed_count = retirees.len(),
                command_count = plan.commands.len(),
                "[options] liste de suivi validée"
            );
            for command in plan.commands {
                let _ = self.settings_tx.send(command);
            }
            if let Some((groupes, actives)) = plan.config {
                self.watchlist_groups = groupes;
                self.suivi_groups_enabled = actives;
                self.persist_config();
            }
        }

        /// Voir `main.rs::tick_watchlist_definitions`.
        fn tick_watchlist_definitions(&mut self) {
            let mut changed = false;
            while let Ok(WatchlistDefinitions { group, entries }) =
                self.watchlist_definitions_rx.try_recv()
            {
                changed |= self.watchlist_groups.set_definitions(&group, &entries);
            }
            if changed {
                self.persist_config();
            }
        }

        /// Voir `main.rs::start_recipe_resolution` — sur un thread, jamais sur la boucle winit.
        fn start_recipe_resolution(&mut self, options_window_id: WindowId, item_id: i64) {
            let (tx, rx) = mpsc::channel();
            self.pending_recipe = Some((options_window_id, rx));
            let catalog = Arc::clone(&self.catalog);
            thread::Builder::new()
                .name("overlay-ui-recipe".into())
                .spawn(move || {
                    let index = catalog.load();
                    let ingredients = overlay_engine::resolve_recipe(item_id, &index);
                    tracing::info!(
                        item_id,
                        ingredient_count = ingredients.len(),
                        "[options] recette résolue"
                    );
                    let _ = tx.send(ingredients);
                })
                .ok();
        }

        /// Voir `main.rs::open_reset_confirm` — la confirmation de remise à zéro du Récap,
        /// par-dessus la fenêtre de jeu d'où le glyphe a été cliqué, une seule à la fois.
        fn open_reset_confirm(
            &mut self,
            event_loop: &ActiveEventLoop,
            game_window: u32,
            rect: GameRect,
            target: ResetTarget,
        ) {
            if self
                .windows
                .values()
                .any(|w| matches!(w.kind, OverlayKind::ResetConfirm(_)))
            {
                return;
            }
            let overlay = Self::create_overlay_window(
                event_loop,
                OverlayKind::ResetConfirm(target),
                game_window,
                "Recap".to_string(),
                rect,
                true,
                true,
                self.combat_on_right,
                // La confirmation couvre la fenêtre de jeu entière — elle ne suit ni le panneau
                // Combat, ni la bande Récap, ni le bouton œil.
                None,
                None,
                FreeAnchor::default(),
            );
            overlay.window.request_redraw();
            self.windows.insert(overlay.window.id(), overlay);
            match target {
                ResetTarget::RecapSession => {
                    tracing::info!("[session] confirmation de remise à zéro ouverte.")
                }
                ResetTarget::WatchlistPosition => {
                    tracing::info!("[suivi] confirmation de replacement ouverte.")
                }
                ResetTarget::CombatPosition => {
                    tracing::info!("[combat] confirmation de replacement ouverte.")
                }
                ResetTarget::QuestPosition => {
                    tracing::info!("[quêtes] confirmation de replacement ouverte.")
                }
                ResetTarget::WatchlistCounter => {
                    tracing::info!(
                        name = self
                            .watchlist_counter_edit
                            .as_ref()
                            .map(|e| e.entry.name.as_str()),
                        "[suivi] modale d'édition du compteur ouverte."
                    )
                }
            }
        }

        /// Voir `main.rs::open_watchlist_counter_edit`.
        fn open_watchlist_counter_edit(
            &mut self,
            event_loop: &ActiveEventLoop,
            game_window: u32,
            rect: GameRect,
            entry: WatchlistEntry,
        ) {
            if self
                .windows
                .values()
                .any(|w| matches!(w.kind, OverlayKind::ResetConfirm(_)))
            {
                return;
            }
            self.watchlist_counter_edit = Some(panels::counter_edit::CounterEditState::new(entry));
            self.open_reset_confirm(event_loop, game_window, rect, ResetTarget::WatchlistCounter);
        }

        /// Voir `main.rs::toggle_combat_collapsed`.
        fn toggle_combat_collapsed(&mut self) {
            self.combat_collapsed = !self.combat_collapsed;
            self.persist_config();
            tracing::info!(
                "[combat] panneau {}.",
                if self.combat_collapsed {
                    "réduit"
                } else {
                    "déplié"
                }
            );
        }

        /// Voir `main.rs::toggle_combat_lock`.
        fn toggle_combat_lock(&mut self) {
            self.combat_locked = !self.combat_locked;
            self.persist_config();
            tracing::info!(
                "[combat] panneau {}.",
                if self.combat_locked {
                    "verrouillé"
                } else {
                    "déverrouillé"
                }
            );
        }

        /// Voir `main.rs::toggle_recap_lock`.
        fn toggle_recap_lock(&mut self) {
            self.recap_locked = !self.recap_locked;
            self.persist_config();
            tracing::info!(
                "[recap] bande {}.",
                if self.recap_locked {
                    "verrouillée"
                } else {
                    "déverrouillée"
                }
            );
        }

        /// Voir `main.rs::answer_reset_confirm`.
        fn answer_reset_confirm(
            &mut self,
            confirm_window_id: WindowId,
            target: ResetTarget,
            confirmed: bool,
        ) {
            self.windows.remove(&confirm_window_id);
            match (target, confirmed) {
                (ResetTarget::RecapSession, true) => {
                    let snapshot = self.snapshot.load();
                    self.recap_session
                        .reset(&snapshot.totals, std::time::SystemTime::now());
                }
                (ResetTarget::RecapSession, false) => {
                    tracing::info!("[session] remise à zéro annulée.")
                }
                (ResetTarget::WatchlistPosition, true) => {
                    self.watchlist_position = None;
                    self.persist_config();
                    self.reposition_watchlist();
                    tracing::info!("[suivi] bandeau revenu à son emplacement d'origine.");
                }
                (ResetTarget::WatchlistPosition, false) => {
                    tracing::info!("[suivi] replacement annulé.")
                }
                (ResetTarget::CombatPosition, true) => {
                    self.combat_position_y = None;
                    self.persist_config();
                    self.reposition_combat();
                    tracing::info!("[combat] panneau revenu à sa hauteur d'origine.");
                }
                (ResetTarget::CombatPosition, false) => {
                    tracing::info!("[combat] replacement annulé.")
                }
                (ResetTarget::QuestPosition, true) => {
                    self.quest.position = None;
                    self.persist_config();
                    self.reposition_kind(OverlayKind::Quest);
                    tracing::info!("[quêtes] panneau revenu à son emplacement d'origine.");
                }
                (ResetTarget::QuestPosition, false) => {
                    tracing::info!("[quêtes] replacement annulé.")
                }
                // Voir `main.rs::answer_reset_confirm`.
                (ResetTarget::WatchlistCounter, true) => match self
                    .watchlist_counter_edit
                    .take()
                    .and_then(panels::counter_edit::CounterEditState::into_command)
                {
                    Some(commande) => {
                        tracing::info!("[suivi] édition du compteur validée.");
                        let _ = self.settings_tx.send(commande);
                    }
                    None => {
                        tracing::info!("[suivi] édition du compteur validée sans changement.")
                    }
                },
                (ResetTarget::WatchlistCounter, false) => {
                    self.watchlist_counter_edit = None;
                    tracing::info!("[suivi] édition du compteur annulée.")
                }
            }
        }

        /// Voir `main.rs::close_options_modal` — unique point de fermeture, rend les raccourcis
        /// globaux au système.
        fn close_options_modal(&mut self, options_window_id: WindowId, raison: &str) {
            self.windows.remove(&options_window_id);
            let refuses = self.hotkeys.resume();
            if !refuses.is_empty() {
                tracing::warn!(
                    "[options] {} raccourci(s) refusé(s) par le système — voir les lignes [raccourcis] ci-dessus.",
                    refuses.len()
                );
            }
            tracing::info!("[options] fenêtre fermée ({raison}).");
        }

        /// **Les suivis qui viennent d'aboutir** — reçus du thread Engine, célébrés, puis retirés
        /// (2026-09-17).
        ///
        /// Appelée à chaque tick de la boucle d'événements, **pas au rendu**, et c'est tout l'intérêt :
        /// décision utilisateur, « le retrait est une conséquence du seuil, pas de l'animation ». Une
        /// fenêtre Suivi masquée, un Suivi coupé, un joueur qui regardait ailleurs : l'entrée aboutie
        /// part quand même.
        ///
        /// Le retrait emprunte le chemin de la suppression groupée du bandeau, sans rien y ajouter :
        /// `SetWatchlistDefinitions` avec la liste amputée → `WatchlistState::apply_definitions`. Le
        /// moteur garde les compteurs des entrées restantes ; la liste revient à l'hôte
        /// (`WatchlistDefinitions`), qui la recopie dans `config.toml`.
        /// Voir `main.rs::App::tick_quests`.
        fn tick_quests(&mut self) {
            let mut window_characters: Vec<String> = Vec::new();
            for overlay in self.windows.values() {
                if overlay.kind == OverlayKind::Quest
                    && !overlay.character_name.is_empty()
                    && !window_characters.contains(&overlay.character_name)
                {
                    window_characters.push(overlay.character_name.clone());
                }
            }
            let roster = self.roster_draft.load();
            if self.quest.poll((**roster).as_ref(), &window_characters) {
                drop(roster);
                self.request_quest_redraw();
            }
        }

        /// Redessine toutes les fenêtres Quêtes — l'avancement est commun à tous les clients.
        fn request_quest_redraw(&self) {
            for overlay in self.windows.values() {
                if overlay.kind == OverlayKind::Quest {
                    overlay.window.request_redraw();
                }
            }
        }

        fn tick_watchlist_completions(&mut self) {
            let now = std::time::Instant::now();
            while let Ok(completed) = self.completions_rx.try_recv() {
                tracing::info!(
                    name = %completed.name,
                    remove = self.completion.remove,
                    animate = self.completion.animates(),
                    "[suivi] entrée complétée"
                );
                self.watchlist_completions.push(
                    completed.key,
                    now,
                    self.completion.removal_delay_seconds(),
                    self.completion.remove,
                );
            }

            // **Redessiner le bandeau tant qu'une tuile célèbre.** La boucle est réactive (§6.1) :
            // sans cette demande, l'animation n'avancerait qu'au tick de 50 ms et au gré des lots du
            // moteur — soit des à-coups visibles sur une couronne qui tourne. Le rythme est rendu à la
            // bande dès la dernière image : trois secondes et demie de 60 Hz, pas une de plus.
            if self.watchlist_completions.is_animating(now) {
                let prochaine = now + COMPLETION_FRAME;
                for overlay in self.windows.values_mut() {
                    if matches!(overlay.kind, OverlayKind::Watchlist) {
                        overlay.next_redraw_at = Some(match overlay.next_redraw_at {
                            Some(deja) => deja.min(prochaine),
                            None => prochaine,
                        });
                    }
                }
            }

            let a_retirer = self.watchlist_completions.drain_due(now);
            if a_retirer.is_empty() {
                return;
            }
            // **La liste de référence est celle du moteur**, relue à l'instant du retrait et non à
            // celui du franchissement : entre les deux, le joueur a pu ajouter une entrée depuis la
            // fenêtre Options ou le site. Repartir d'une copie prise 3,5 s plus tôt la ferait
            // disparaître.
            let definitions: Vec<WatchlistEntry> = self
                .watchlist
                .load()
                .iter()
                .filter(|entry| {
                    !a_retirer.contains(&panels::suivi_tab::key_of(&entry.name, entry.catalog_id))
                })
                .cloned()
                .collect();
            // Rien à écrire si aucune des clés ne correspond plus à une entrée vivante : elles ont pu
            // être retirées entre-temps depuis la fenêtre Options ou le site. Réécrire la clé pour
            // rien repousserait son horodatage, et le « dernier écrivain gagne » du serveur ferait
            // perdre une modification faite ailleurs (même précaution que `commit_suivi`).
            if definitions.len() == self.watchlist.load().len() {
                return;
            }
            tracing::info!(
                retirees = a_retirer.len(),
                restantes = definitions.len(),
                "[suivi] entrées complétées retirées, réplication au compte en route"
            );
            let _ = self
                .settings_tx
                .send(EngineCommand::SetWatchlistDefinitions {
                    definitions,
                    // Rien à oublier en plus : l'entrée complétée quitte la liste sans y revenir,
                    // exactement comme un retrait depuis le bandeau. Le jour où elle est recréée,
                    // c'est une entrée neuve, qui repart de la valeur de son mode.
                    retirees: Vec::new(),
                });
        }

        /// Lance l'explorateur de fichiers natif (`rfd`) sur un thread dédié — bloquant côté OS,
        /// ne doit JAMAIS geler la boucle winit (même raison que tous les threads réseau de ce
        /// dépôt, voir §7.3 du plan pour la justification appliquée à `overlay-sync`). Le résultat
        /// (chemin choisi, ou `None` si l'utilisateur a annulé le dialogue) revient par
        /// `self.pending_dialog`, sondé à chaque `about_to_wait`.
        fn start_file_dialog(&mut self) {
            let (tx, rx) = mpsc::channel();
            self.pending_dialog = Some(rx);
            thread::Builder::new()
                .name("overlay-ui-file-dialog".into())
                .spawn(move || {
                    // Filtre par EXTENSION uniquement (`rfd` ne sait pas filtrer par nom de fichier
                    // exact) — le garde-fou du NOM exact (`wakfu.log`) est appliqué après coup par
                    // `App::validate_and_commit_options`/`discovery::validate_log_path`, jamais
                    // sauté même si l'utilisateur choisit un `.log` mal nommé dans le dialogue.
                    let picked = rfd::FileDialog::new()
                        .set_title("Sélectionner le fichier wakfu.log")
                        .add_filter("wakfu.log", &["log"])
                        .pick_file();
                    let _ = tx.send(picked);
                })
                .expect("échec de création du thread de dialogue de fichier");
        }

        /// Valide `raw` (contenu du champ texte au moment du clic sur "Valider", ou chemin choisi
        /// par le dialogue natif) via `discovery::validate_log_path` — voir §5.1 du plan : « il ne
        /// peut sélectionner qu'un fichier wakfu.log [...] des guards pour éviter de sélectionner
        /// n'importe quoi ». Sur succès : persiste (`config::save`), recharge l'Engine À CHAUD
        /// (`EngineCommand::ChangeLogPath`, jamais de redémarrage du binaire) et ferme la modale —
        /// « lorsqu'il valide [...] c'est ce nouveau fichier qui est lu de manière continue ». Sur
        /// échec : la modale RESTE ouverte, le message d'erreur est écrit dans son état pour le
        /// prochain redessin (voir `OptionsModalState::error`) — rien n'est pris en compte tant que
        /// la validation n'a pas réussi.
        /// Recolle chaque bandeau Suivi sur sa fenêtre de jeu — voir
        /// `main.rs::App::reposition_watchlist`, même rôle : le replacement doit se voir dans la
        /// même passe que le geste qui l'a demandé.
        fn reposition_watchlist(&mut self) {
            self.reposition_kind(OverlayKind::Watchlist);
            self.request_watchlist_redraw();
        }

        /// Voir `main.rs::App::free_anchor`.
        fn free_anchor(&self) -> FreeAnchor {
            FreeAnchor {
                click_through_offset: self.click_through_position,
                watchlist_offset: self.watchlist_position,
                quest_offset: self.quest.position,
                watchlist_state: watchlist_placement::StripState {
                    tracking_enabled: self.features.suivi,
                    vertical: self.watchlist_vertical,
                    ..Default::default()
                },
                ..FreeAnchor::default()
            }
        }

        /// Recolle chaque panneau Combat sur sa fenêtre de jeu — voir
        /// `main.rs::App::reposition_combat`.
        fn reposition_combat(&mut self) {
            self.reposition_kind(OverlayKind::Combat);
        }

        /// Recolle toutes les fenêtres d'une zone, fenêtres de jeu inchangées.
        fn reposition_kind(&mut self, kind: OverlayKind) {
            let recap_position = self.recap_position;
            let free = self.free_anchor();
            let combat_on_right = self.combat_on_right;
            let combat_position_y = self.combat_position_y;
            for overlay in self.windows.values_mut() {
                if overlay.kind == kind {
                    let rect = overlay.game_rect;
                    Self::reposition(
                        overlay,
                        rect,
                        combat_on_right,
                        combat_position_y,
                        recap_position,
                        free,
                    );
                }
            }
        }

        /// Écrit `config.toml` en entier depuis l'état courant — voir
        /// `main.rs::App::persist_config`, même contenu et même raison d'être le seul endroit qui
        /// sache ce que la config doit porter.
        fn persist_config(&self) {
            let mut saved = config::OverlayConfig {
                log_path: Some(self.log_path.clone()),
                combat_always_visible: self.combat_always_visible,
                combat_on_right: self.combat_on_right,
                turn_notification: self.turn_notification,
                turn_notification_muted: self.turn_notification_muted,
                auto_update: self.auto_update,
                verbose_log: self.verbose_log,
                ..Default::default()
            };
            saved.set_shortcuts(self.hotkeys.bindings());
            saved.set_chat_toast(self.chat_toast);
            saved.set_countdown_toast(self.countdown_toast);
            saved.set_completion(self.completion);
            saved.set_recap_resume(self.recap_session.resume_settings());
            saved.set_recap_position(self.recap_position);
            saved.set_click_through_position(self.click_through_position);
            saved.set_watchlist_position(self.watchlist_position);
            saved.watchlist_vertical = self.watchlist_vertical;
            saved.recap_locked = self.recap_locked;
            saved.set_quest_position(self.quest.position);
            saved.quest_locked = self.quest.locked;
            saved.quest_compact = self.quest.compact;
            saved.combat_position_y = self.combat_position_y;
            saved.combat_locked = self.combat_locked;
            saved.combat_collapsed = self.combat_collapsed;
            saved.set_features(self.features);
            saved.set_alert_mutes(self.alert_mutes);
            saved.set_alert_volumes(self.alert_volumes);
            saved.suivi_groups_enabled = self.suivi_groups_enabled;
            saved.suivi_track_hdv_retrievals = self.suivi_track_hdv_retrievals;
            saved.watchlist_groups = self.watchlist_groups.clone();
            config::save(&saved);
        }

        /// **Ce que le volet « Paramètres » de la Carte vient d'écrire** (2026-09-22) — appliqué et
        /// persisté tout de suite.
        ///
        /// C'est toute la différence avec [`Self::validate_and_commit_options`] : la fenêtre Options
        /// travaille sur un brouillon que « Valider » commit d'un bloc, la Carte n'en a pas. Chaque
        /// case est son propre engagement, donc chaque geste passe ici, et le fichier est réécrit une
        /// fois par geste — `config::save` l'écrit en entier de toute façon.
        ///
        /// Le chemin de `wakfu.log` est le seul réglage qui puisse être refusé : un chemin invalide
        /// est journalisé et ignoré, le reste du volet s'applique quand même.
        fn apply_card_settings(&mut self, settings: &panels::login::CardSettings) {
            use panels::notifications::ToastClose as _;
            let mut features = self.features;
            features.recap = settings.recap;
            features.recap_cells.duration = settings.recap_duration;
            features.recap_cells.fights = settings.recap_fights;
            features.recap_cells.challenges = settings.recap_challenges;
            features.combat = settings.combat;
            features.spells = settings.spells;
            if features != self.features {
                self.features = features;
                let _ = self
                    .settings_tx
                    .send(EngineCommand::SetFeatures(self.features));
            }

            self.combat_always_visible = settings.combat_always_visible;
            self.combat_on_right = settings.combat_on_right;
            self.turn_notification = settings.turn_notification;
            self.turn_notification_muted = settings.turn_notification_muted;

            // Les quatre volumes (2026-09-30) — posés sur le module audio, comme à la validation de la
            // fenêtre Options.
            let volumes = settings.volumes.clamped();
            if volumes != self.alert_volumes {
                self.alert_volumes = volumes;
                overlay_ui::alert_sound::set_volumes(self.alert_volumes);
            }

            let mut mutes = self.alert_mutes;
            mutes.suivi = settings.suivi_muted;
            mutes.chat = settings.chat_muted;
            if mutes != self.alert_mutes {
                self.alert_mutes = mutes;
                let _ = self
                    .settings_tx
                    .send(EngineCommand::SetAlertMutes(self.alert_mutes));
            }

            let mut countdown = self.countdown_toast;
            countdown.manual_close = !settings.suivi_auto_close;
            countdown.duration_seconds = settings.suivi_seconds;
            if countdown != self.countdown_toast {
                self.countdown_toast = countdown;
                let _ = self
                    .settings_tx
                    .send(EngineCommand::SetCountdownToast(self.countdown_toast));
            }

            let mut chat_toast = self.chat_toast;
            chat_toast.manual_close = !settings.chat_auto_close;
            chat_toast.duration_seconds = settings.chat_seconds;
            if chat_toast != self.chat_toast {
                self.chat_toast = chat_toast;
                let _ = self
                    .settings_tx
                    .send(EngineCommand::SetChatToast(self.chat_toast));
            }

            self.completion.remove = settings.suivi_remove_on_complete;
            self.completion.animate = settings.suivi_completion_animation;

            let mut resume = self.recap_session.resume_settings();
            resume.enabled = settings.recap_resume;
            resume.minutes = settings.recap_resume_minutes;
            self.recap_session.set_resume_settings(resume);

            // Le profil d'alertes : appliqué et enregistré par le thread Engine, comme `commit_alerts`.
            if settings.alerts_available {
                let connu = self.alert_profile.load();
                if let Some(profil) = connu.as_ref().as_ref() {
                    let mut draft = profil.clone();
                    draft.set_manual_close(!settings.alerts_auto_close);
                    draft.set_duration(settings.alerts_seconds);
                    if &draft != profil {
                        let _ = self.settings_tx.send(EngineCommand::SetAlertProfile(draft));
                    }
                }
            }

            overlay_ui::autostart::apply(settings.start_with_os);

            if settings.verbose_log != self.verbose_log {
                self.verbose_log = settings.verbose_log;
                logging::set_verbose(self.verbose_log);
            }

            let candidate = PathBuf::from(settings.log_path.trim());
            if !candidate.as_os_str().is_empty() && candidate != self.log_path {
                match discovery::validate_log_path(&candidate) {
                    Ok(()) => {
                        tracing::info!("[carte] nouveau fichier de log : {}", candidate.display());
                        self.log_path = candidate.clone();
                        let _ = self
                            .settings_tx
                            .send(EngineCommand::ChangeLogPath(candidate));
                    }
                    Err(err) => tracing::info!("[carte] chemin refusé : {}", err.message()),
                }
            }

            self.persist_config();
            // Le geste et son effet dans la même passe — même raison que « Valider ».
            self.sync_panel_visibility();
        }

        fn validate_and_commit_options(
            &mut self,
            options_window_id: WindowId,
            commit: options_modal::OptionsCommit,
        ) {
            let candidate = PathBuf::from(commit.path.trim());
            match options_modal::check_committed_log_path(&candidate, &self.log_path) {
                Ok(()) => {
                    // Rechargé seulement si le chemin a CHANGÉ — même garde que `main.rs` : un
                    // `ChangeLogPath` à chemin identique rejouait tout le fichier dans une session
                    // qui gardait son état, et dupliquait le combat en cours (2026-09-12).
                    let path_changed = candidate != self.log_path;
                    if path_changed {
                        tracing::info!(
                            "[options] nouveau fichier de log validé : {}",
                            candidate.display()
                        );
                        self.log_path = candidate.clone();
                        let _ = self
                            .settings_tx
                            .send(EngineCommand::ChangeLogPath(candidate.clone()));
                    } else {
                        tracing::info!("[options] chemin de log inchangé, moteur non touché.");
                    }
                    let combat_changed = commit.combat_always_visible != self.combat_always_visible;
                    if combat_changed {
                        self.combat_always_visible = commit.combat_always_visible;
                        tracing::info!(
                            "[options] panneau de combat en dehors des combats : {}",
                            if self.combat_always_visible {
                                "affiché"
                            } else {
                                "masqué"
                            }
                        );
                    }
                    // Le côté du panneau (2026-09-17) — voir `main.rs`, même mécanique : le
                    // balayage des fenêtres de jeu recolle l'overlay à son nouvel ancrage, et le
                    // rendu lit le nouveau côté à la frame suivante.
                    let side_changed = commit.combat_on_right != self.combat_on_right;
                    if side_changed {
                        self.combat_on_right = commit.combat_on_right;
                        tracing::info!(
                            "[options] panneau de combat : {}",
                            if self.combat_on_right {
                                "à droite"
                            } else {
                                "à gauche"
                            }
                        );
                    }
                    let turn_changed = commit.turn_notification != self.turn_notification;
                    if turn_changed {
                        self.turn_notification = commit.turn_notification;
                        tracing::info!(
                            "[options] notification de tour : {}",
                            if self.turn_notification {
                                "activée"
                            } else {
                                "désactivée"
                            }
                        );
                        // La lecture du widget passe par une capture de fenêtre sans focus, tranchée
                        // sous Windows (spike S4) et pas encore sous X11 (`XCompositeNameWindowPixmap`,
                        // §14 point 7 du plan) : le réglage est persisté, il ne fait rien ici.
                        if self.turn_notification {
                            tracing::warn!(
                                "[tour] la notification de tour n'est pas encore disponible sous                                  Linux — réglage enregistré, sans effet pour l'instant."
                            );
                        }
                    }
                    let turn_muted_changed =
                        commit.turn_notification_muted != self.turn_notification_muted;
                    if turn_muted_changed {
                        self.turn_notification_muted = commit.turn_notification_muted;
                    }
                    // Les trois interrupteurs (2026-09-15) — voir `main.rs` : le thread Engine
                    // est prévenu dès qu'ils bougent, le bandeau lit `self.features` au rendu.
                    let features_changed = commit.features != self.features;
                    if features_changed {
                        self.features = commit.features;
                        tracing::info!(
                            suivi = self.features.suivi,
                            alertes = self.features.alerts,
                            recherche = self.features.chat,
                            combat = self.features.combat,
                            sorts = self.features.spells,
                            recap = self.features.recap,
                            recap_duree = self.features.recap_cells.duration,
                            recap_combats = self.features.recap_cells.fights,
                            recap_challenges = self.features.recap_cells.challenges,
                            "[options] fonctionnalités actives mises à jour"
                        );
                        let _ = self
                            .settings_tx
                            .send(EngineCommand::SetFeatures(self.features));
                    }
                    // Les deux sourdines (2026-09-15) — voir `main.rs` : seul le thread Engine
                    // a besoin de savoir quels sons se taisent, une sourdine ne se voit pas.
                    let mutes_changed = commit.mutes != self.alert_mutes;
                    if mutes_changed {
                        self.alert_mutes = commit.mutes;
                        tracing::info!(
                            suivi = self.alert_mutes.suivi,
                            chat = self.alert_mutes.chat,
                            "[options] sons d'alerte coupés mis à jour"
                        );
                        let _ = self
                            .settings_tx
                            .send(EngineCommand::SetAlertMutes(self.alert_mutes));
                    }
                    // Les quatre volumes (2026-09-30) — voir `main.rs` : posés sur le module
                    // audio, que le thread Engine lit à chaque son.
                    if commit.volumes != self.alert_volumes {
                        self.alert_volumes = commit.volumes;
                        overlay_ui::alert_sound::set_volumes(self.alert_volumes);
                        tracing::info!(
                            tour = self.alert_volumes.turn,
                            suivi = self.alert_volumes.suivi,
                            alertes = self.alert_volumes.alertes,
                            chat = self.alert_volumes.chat,
                            "[options] volumes des sons d'alerte mis à jour"
                        );
                    }
                    // La fermeture de la carte de décompte (2026-09-16) — voir `main.rs` : c'est
                    // le thread Engine qui pose `hide_at` quand l'alerte naît.
                    let countdown_toast_changed = commit.countdown_toast != self.countdown_toast;
                    if countdown_toast_changed {
                        self.countdown_toast = commit.countdown_toast;
                        tracing::info!(
                            duration_seconds = self.countdown_toast.duration_seconds,
                            manual_close = self.countdown_toast.manual_close,
                            "[options] fermeture de la carte de décompte mise à jour"
                        );
                        let _ = self
                            .settings_tx
                            .send(EngineCommand::SetCountdownToast(self.countdown_toast));
                    }
                    // **Les deux réglages de complétion (2026-09-17)** — ils ne partent PAS au
                    // thread Engine, contrairement à la fermeture ci-dessus : le moteur ne sait rien
                    // de la célébration ni du retrait, c'est l'hôte qui les décide à réception de la
                    // complétion (voir `about_to_wait`).
                    // **Le suivi des objets récupérés de l'HDV (2026-10-05)** — part au thread Engine :
                    // c'est le moteur qui décide si un retrait fait monter le compteur.
                    // **Les quêtes suivies (2026-11-30)** — liste, modes d'effacement et heure du
                    // nouveau jour, repris par l'hôte sans toucher aux validations en cours.
                    if let Some(quests) = commit.quests.as_ref() {
                        self.quest.host.apply_options(quests);
                        tracing::info!(
                            count = quests.quests.len(),
                            "[options] quêtes suivies mises à jour"
                        );
                        self.request_quest_redraw();
                    }
                    let hdv_retrievals_changed =
                        commit.suivi_track_hdv_retrievals != self.suivi_track_hdv_retrievals;
                    if hdv_retrievals_changed {
                        self.suivi_track_hdv_retrievals = commit.suivi_track_hdv_retrievals;
                        tracing::info!(
                            track = self.suivi_track_hdv_retrievals,
                            "[options] suivi des objets récupérés de l'HDV mis à jour"
                        );
                        let _ = self.settings_tx.send(EngineCommand::SetTrackHdvRetrievals(
                            self.suivi_track_hdv_retrievals,
                        ));
                    }
                    if commit.completion != self.completion {
                        self.completion = commit.completion;
                        tracing::info!(
                            remove = self.completion.remove,
                            animate = self.completion.animates(),
                            "[options] complétion d'un suivi mise à jour"
                        );
                    }
                    // La reprise de la session du Récap (2026-09-17) — voir `main.rs`.
                    let recap_resume_changed =
                        commit.recap_resume != self.recap_session.resume_settings();
                    if recap_resume_changed {
                        self.recap_session.set_resume_settings(commit.recap_resume);
                        tracing::info!(
                            enabled = commit.recap_resume.enabled,
                            minutes = commit.recap_resume.minutes,
                            "[options] reprise de la session du récap mise à jour"
                        );
                    }
                    // Raccourcis (2026-09-13) — voir `main.rs` : `apply` pendant la suspension ne
                    // touche pas encore l'OS, c'est `close_options_modal` qui enregistre.
                    let shortcuts_changed = commit.shortcuts != *self.hotkeys.bindings();
                    if shortcuts_changed {
                        tracing::info!("[options] raccourcis personnalisés mis à jour.");
                        self.hotkeys.apply(commit.shortcuts);
                    }
                    // **Le démarrage avec l'ordinateur (2026-09-16)** — le seul réglage de cette fenêtre
                    // qui ne passe NI par la config NI par le thread Engine : il s'inscrit dans le système
                    // (voir `autostart`, doc de module). `apply` compare à l'état réel avant d'écrire, et
                    // n'échoue jamais bruyamment — un refus du système laisse simplement la case revenir
                    // sur son état réel à la prochaine ouverture.
                    overlay_ui::autostart::apply(commit.start_with_os);
                    // **La mise à jour automatique (2026-09-15)** — persistée, effective au prochain lancement :
                    // c'est là que la première commande au thread de mise à jour se décide.
                    let auto_update_changed = commit.auto_update != self.auto_update;
                    if auto_update_changed {
                        self.auto_update = commit.auto_update;
                        tracing::info!(
                            "[options] mise à jour automatique au démarrage : {}",
                            if self.auto_update {
                                "activée"
                            } else {
                                "désactivée"
                            }
                        );
                    }
                    // **Le journal détaillé (2026-09-18, constat C6)** — appliqué À CHAUD, voir
                    // `main.rs` pour le motif.
                    let verbose_log_changed = commit.verbose_log != self.verbose_log;
                    if verbose_log_changed {
                        self.verbose_log = commit.verbose_log;
                        logging::set_verbose(self.verbose_log);
                    }
                    // La config est réécrite EN ENTIER, et seulement si l'un des réglages a bougé —
                    // même raison que `main.rs` : le fichier est réécrit d'un bloc.
                    let chat_toast_changed = self.commit_chat(options_window_id);
                    self.commit_personnages(options_window_id);
                    if path_changed
                        || combat_changed
                        || side_changed
                        || turn_changed
                        || turn_muted_changed
                        || shortcuts_changed
                        || chat_toast_changed
                        || features_changed
                        || mutes_changed
                        || countdown_toast_changed
                        || hdv_retrievals_changed
                        || recap_resume_changed
                        || auto_update_changed
                        || verbose_log_changed
                    {
                        // **`persist_config` et rien d'autre** (2026-09-17) : cette liste de
                        // champs vivait ici en double de celle de `persist_config`, et elle avait
                        // déjà divergé — la position ET le verrou de la bande Récap y manquaient,
                        // si bien que valider cette fenêtre sous Linux effaçait du disque une
                        // bande qu'on venait de déplacer. C'est exactement le risque que la doc de
                        // `main.rs::App::persist_config` annonce (« deux copies de cette liste
                        // auraient divergé au premier réglage ajouté »), et la hauteur du panneau
                        // Combat en aurait été la troisième victime. `self.log_path` porte déjà le
                        // chemin validé (voir plus haut), il n'y a donc rien à passer.
                        self.persist_config();
                    }
                    // « Valider » commit TOUS les onglets — voir `main.rs`.
                    self.commit_alerts(options_window_id);
                    self.commit_suivi(options_window_id);
                    self.close_options_modal(options_window_id, "Valider");
                    // Sans cet appel, cocher la case ne se verrait qu'au prochain tick
                    // d'`about_to_wait` — même raison que `main.rs`.
                    self.sync_panel_visibility();
                }
                Err(err) => {
                    tracing::info!("[options] chemin refusé : {}", err.message());
                    if let Some(overlay) = self.windows.get_mut(&options_window_id) {
                        if let Some(state) = &mut overlay.options_state {
                            options_modal::reject_log_path(state, err.message());
                        }
                        overlay.window.request_redraw();
                    }
                }
            }
        }
    }

    impl ApplicationHandler<UserEvent> for App {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            // Processus d'historique : la fenêtre d'historique seule — ni icône de notification,
            // ni Carte, ni fenêtre sur le jeu (voir `main.rs`, même branche).
            if self.standalone {
                if let Some(tab) = self.history_on_start.take() {
                    self.open_history_window(event_loop, panels::history::HistoryTab::parse(&tab));
                    // Fenêtre refusée (serveur X, GPU) : un processus sans fenêtre ne servirait
                    // à rien et ne se fermerait jamais — il s'arrête tout de suite.
                    if !self
                        .windows
                        .values()
                        .any(|w| w.kind == OverlayKind::History)
                    {
                        logging::log_session_end("fenêtre d'historique refusée");
                        event_loop.exit();
                    }
                }
                return;
            }
            self.install_tray();
            if let Some(tab) = self.history_on_start.take() {
                self.open_history_window(event_loop, panels::history::HistoryTab::parse(&tab));
            }
            self.sync_session_windows(event_loop);
            self.sync_windows(event_loop);
            if !self.banner_printed {
                tracing::info!("=== wakfu-companion-overlay (Linux/X11, §17.2 du plan) ===");
                // Chemin EXPURGÉ du nom d'utilisateur du système (constat C6 de
                // `docs/analyse-rgpd.md`, `overlay_ingest::privacy`) : la forme du chemin — Steam,
                // Wine, installation native, dossier déplacé — reste entière, c'est elle qu'on lit
                // ici ; le chemin réel part en `debug` (« Journal détaillé »).
                tracing::info!(
                    "Suivi de {}",
                    overlay_ingest::privacy::redact_path(&self.log_path)
                );
                tracing::debug!(path = %self.log_path.display(), "chemin de journal suivi");
                // Libellés LUS dans les raccourcis effectifs (personnalisables) : une bannière
                // qui annoncerait les défauts à qui les a changés serait un contresens.
                let bindings = self.hotkeys.bindings();
                tracing::info!(
                    "Un compte est obligatoire : la fenêtre de connexion reste seule à l'écran \
                     tant qu'aucun n'est lié. \
                     {} pour basculer interactif / clic-traversant. \
                     {} pour la fenêtre Options, dont l'onglet « Raccourcis » et le bouton \
                     « Fermer l'overlay » (ou Ctrl+C dans ce terminal) pour quitter.",
                    bindings.label(ShortcutAction::Toggle),
                    bindings.label(ShortcutAction::Options),
                );
                self.banner_printed = true;
            }
        }

        fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
            match event {
                UserEvent::NewSnapshot | UserEvent::StartupProgress | UserEvent::UpdateProgress => {
                    for overlay in self.windows.values() {
                        overlay.window.request_redraw();
                    }
                }
            }
        }

        fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
            // Renseigné éventuellement PAR l'emprunt de `overlay` ci-dessous (voir la fin de cette
            // fonction) — regroupé plutôt que de multiples `bool`/`Option` séparés, pour un seul
            // `match` final au lieu de plusieurs `if` empilés. Ne fait AUCUN appel `&mut self`
            // avant la fin de cette fonction : `overlay` (obtenu juste après) emprunte
            // `self.windows` pour toute la durée de son dernier usage (NLL), un appel `&mut self`
            // plus tôt romprait la compilation.
            enum PostRedraw {
                None,
                /// Fenêtre de jeu **depuis laquelle** la modale est demandée — son XID et son
                /// rectangle. Voir `App::open_options_modal`. Le troisième champ est l'onglet à
                /// ouvrir — "+" demande « Suivi », "Options" demande « Paramètres » (voir
                /// `render_content::RenderOutcome::open_watchlist`/`open_options`).
                OpenOptions(u32, GameRect, options_modal::OptionsTab),
                CloseOptions,
                /// Glyphe de remise à zéro du Récap cliqué — voir `main.rs`.
                OpenResetConfirm(u32, GameRect, ResetTarget),
                /// La confirmation a répondu — voir `main.rs`.
                AnswerResetConfirm(ResetTarget, bool),
                /// Crayon d'une tuile du bandeau cliqué — voir `main.rs`.
                OpenWatchlistCounterEdit(u32, GameRect, WatchlistEntry),
                /// Le cadenas de la bande Récap vient d'être cliqué (voir `toggle_recap_lock`).
                ToggleRecapLock,
                /// Le cadenas du panneau Combat vient d'être cliqué (voir `toggle_combat_lock`).
                ToggleCombatLock,
                /// La flèche de repli du panneau Combat vient d\'être cliquée (voir `toggle_combat_collapsed`).
                ToggleCombatCollapsed,
                /// Le bouton œil vient d'être cliqué (voir `toggle_interactive`).
                ToggleInteractive,
                /// Carte d'alerte de chat cliquée — voir `main.rs`.
                Whisper(String),
                BrowseOptions,
                /// Ce que « Valider » emporte de l'onglet « Paramètres » — voir
                /// `options_modal::OptionsCommit`.
                ValidateOptions(options_modal::OptionsCommit),
                /// Résoudre les ingrédients de cet objet pour la fenêtre de recette.
                ResolveRecipe(i64),
                /// Section « Mise à jour » de la fenêtre Options — voir `main.rs`.
                CheckUpdate,
                InstallUpdate,
                /// « Supprimer les données locales », après confirmation — voir `main.rs`
                /// (constat C5 de `docs/analyse-rgpd.md` §3.5) : tout ce que l'overlay a écrit
                /// sur cette machine est effacé, puis le programme s'arrête.
                PurgeLocalData,
                /// Un réglage du volet « Paramètres » de la Carte — voir `main.rs`.
                ApplyCardSettings(Box<panels::login::CardSettings>),
                /// Un bouton d'essai du son du volet « Paramètres » de la Carte.
                TestCardSound(panels::login::CardSound),
                /// « Retour » d'un volet de la Carte.
                CloseCard,
                /// « Réessayer » de l'écran « Mise à jour requise ».
                RetryUpdate,
                /// « Fermer l'overlay », après confirmation — voir `main.rs`.
                Quit,
                /// « Redémarrer », après confirmation — voir `main.rs`.
                Restart,
                /// « Mettre à jour maintenant » de l'écran de mise à jour manuelle — voir
                /// `main.rs`.
                StartManualUpdate,
                /// « Fermer » / « Plus tard » de l'écran de mise à jour manuelle.
                CloseManualUpdate,
                /// Croix de la fenêtre d'historique (ou fermeture par le gestionnaire de
                /// fenêtres) — voir `App::close_history_window`.
                CloseHistory,
            }
            let mut post_redraw = PostRedraw::None;
            // La bande Récap vient d'être reposée : la config est réécrite une fois le geste
            // fini — voir `main.rs::App::redraw`, même drapeau et même raison (une position
            // perdue ne se rattrape pas, elle ne doit pas dépendre d'un `PostRedraw` qu'une
            // autre action écraserait).
            let mut persist_recap_position = false;
            // Même mécanique pour la hauteur du panneau Combat (2026-09-17).
            let mut persist_combat_position = false;
            // Et pour le bouton œil (2026-09-28).
            let mut persist_click_through_position = false;
            // Position ou orientation du bandeau Suivi changée cette frame (2026-09-28).
            let mut persist_watchlist = false;
            // Le panneau des quêtes — voir `main.rs::App::redraw`.
            let mut persist_quest = false;
            let mut quest_changed = false;

            let Some(overlay) = self.windows.get_mut(&id) else {
                return;
            };

            let response = overlay
                .gpu
                .egui_winit
                .on_window_event(&overlay.window, &event);
            if response.repaint {
                overlay.window.request_redraw();
            }

            match event {
                WindowEvent::CloseRequested => {
                    // **La croix de la fenêtre Options ferme la MODALE, pas l'overlay.** Elle quittait
                    // tout jusqu'au 2026-09-12 : cette fenêtre est la seule focalisable (§9.1 du plan),
                    // donc la seule dont la croix est réellement atteignable à la souris, et elle
                    // tuait la session entière. Avec des modifications en attente, elle passe par la
                    // même garde que « Annuler » et Échap — les trois gestes ferment la même chose.
                    if overlay.kind == OverlayKind::Options {
                        match overlay.options_state.as_mut() {
                            Some(state) if state.is_dirty() => {
                                state.pending_close = true;
                                overlay.window.request_redraw();
                            }
                            _ => post_redraw = PostRedraw::CloseOptions,
                        }
                    } else if overlay.kind == OverlayKind::History {
                        // Alt+F4 sur la fenêtre d'historique : elle seule se ferme — voir `main.rs`.
                        post_redraw = PostRedraw::CloseHistory;
                    } else if let OverlayKind::ResetConfirm(target) = overlay.kind {
                        // Fermer la question, c'est répondre « Non ».
                        post_redraw = PostRedraw::AnswerResetConfirm(target, false);
                    } else if overlay
                        .login_state
                        .as_ref()
                        .is_some_and(|state| state.manual_update)
                    {
                        // La croix de l'écran de mise à jour ferme CET écran, pas l'overlay —
                        // voir `main.rs`.
                        post_redraw = PostRedraw::CloseManualUpdate;
                    } else {
                        logging::log_session_end("fermeture de fenêtre");
                        event_loop.exit();
                    }
                }
                // **Aucun filet « Échap quitte l'overlay »** — retiré le 2026-09-17 en même
                // temps que son jumeau de `main.rs`, pour la même raison et avec le même
                // raisonnement (voir le commentaire là-bas) : les fenêtres overlay PEUVENT
                // recevoir le focus clavier, et une touche nue qui arrête le programme fermait
                // la session d'un geste aussi ordinaire que « cliquer Options puis taper Échap ».
                // Échap appartient aux panneaux qui le lisent ; les sorties propres sont le
                // bouton « Fermer l'overlay », la zone de notification, la fermeture de fenêtre
                // (`CloseRequested` ci-dessus) et Ctrl+C.
                WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                    let max_dim = overlay.gpu.device.limits().max_texture_dimension_2d;
                    overlay.gpu.config.width = size.width.min(max_dim);
                    overlay.gpu.config.height = size.height.min(max_dim);
                    overlay
                        .gpu
                        .surface
                        .configure(&overlay.gpu.device, &overlay.gpu.config);
                }
                // Fenêtre `Combat` masquée hors combat (voir `sync_panel_visibility`) : rien à
                // peindre ni à présenter. C'est `sync_panel_visibility` qui redemande un
                // redessin en la faisant réapparaître.
                WindowEvent::RedrawRequested if !overlay.visible => {}
                WindowEvent::RedrawRequested => {
                    let snapshot = self.snapshot.load();
                    let fight = snapshot.fight_for_character(&overlay.character_name);
                    let watchlist_all = self.watchlist.load_full();
                    // Suivi coupé : le bandeau n'affiche plus aucune tuile, le carré de contrôle
                    // reste — voir `main.rs`, même raisonnement et mêmes conséquences.
                    let watchlist: &[WatchlistEntry] = if self.features.suivi {
                        &watchlist_all
                    } else {
                        &[]
                    };
                    let watchlist_toast = self.watchlist_toast.load_full();
                    let watchlist_toast = watchlist_toast.as_ref().as_ref();
                    let now = std::time::Instant::now();

                    // Le gabarit du bandeau Suivi — taille ET position, extension de survol du
                    // bandeau vertical comprise — voir `main.rs`, même calcul partagé
                    // (`watchlist_placement::plan`).
                    let mut watchlist_plan = None;
                    if overlay.kind == OverlayKind::Watchlist {
                        let toast = watchlist_toast.map(|toast| {
                            panels::watchlist::toast_extent(&overlay.gpu.egui_ctx, toast)
                        });
                        let hovered = self.interactive
                            && overlay.watchlist_plan.is_some_and(|plan| {
                                self.game_window.cursor_position().is_some_and(|cursor| {
                                    watchlist_placement::hovers(cursor, &plan)
                                })
                            });
                        let state = watchlist_placement::StripState {
                            entry_count: watchlist.len(),
                            tracking_enabled: self.features.suivi,
                            toast,
                            select_open: self.watchlist_selection.is_open(),
                            vertical: self.watchlist_vertical,
                            hovered,
                        };
                        let plan = watchlist_placement::plan(
                            state,
                            self.watchlist_position,
                            client_area(overlay.game_rect),
                            overlay.window.scale_factor(),
                        );
                        overlay.watchlist_state = Some(state);
                        overlay.watchlist_plan = Some(plan);
                        watchlist_plan = Some(plan);
                        let (target_width, target_height) = plan.size;
                        let position = PhysicalPosition::new(plan.position.0, plan.position.1);
                        if overlay.last_position != Some(position) {
                            overlay.window.set_outer_position(position);
                            overlay.last_position = Some(position);
                        }
                        if overlay.last_watchlist_width != Some(target_width)
                            || overlay.last_watchlist_height != Some(target_height)
                        {
                            // Sur X11, contrairement à Windows (voir `main.rs::
                            // reconfigure_surface`), `request_inner_size` renvoie `None` (résolu
                            // de façon asynchrone) : le vrai `WindowEvent::Resized` qui suit
                            // reconfigure la surface lui-même, voir la branche ci-dessus.
                            let _ =
                                overlay
                                    .window
                                    .request_inner_size(winit::dpi::LogicalSize::new(
                                        target_width,
                                        target_height,
                                    ));
                            overlay.last_watchlist_width = Some(target_width);
                            overlay.last_watchlist_height = Some(target_height);
                        }
                    }

                    let catalog = self.catalog.load();
                    let game_servers = self.game_servers.load();
                    // La modale Options force sa propre interactivité (voir
                    // `App::open_options_modal`) — jamais assujettie à `self.interactive` (mode
                    // clic-traversant global de Combat/Suivi), sans quoi elle deviendrait
                    // elle-même traversable si l'utilisateur avait basculé ce mode juste avant.
                    let interactive = matches!(
                        overlay.kind,
                        OverlayKind::Options
                            | OverlayKind::Login
                            | OverlayKind::History
                            | OverlayKind::ResetConfirm(_)
                    ) || self.interactive;
                    let this_game_rect = overlay.game_rect;
                    let this_game_window = overlay.game_window;
                    let overlay_kind = overlay.kind;
                    // **Le bouton œil survolé s'étend pour son infobulle** (2026-09-28) — voir
                    // `main.rs`, même calcul : survol lu sur le curseur d'ÉCRAN, fenêtre étendue
                    // ou rétractée dans la même frame, bouton immobile à l'écran.
                    let mut click_through_tip = click_through::ClickThroughTip::default();
                    if overlay.kind == OverlayKind::ClickThrough {
                        let scale = overlay.window.scale_factor();
                        let client = client_area(overlay.game_rect);
                        let base =
                            click_through_window(self.click_through_position, false, client, scale);
                        let hovered = self.click_through_drag.is_none()
                            && self.game_window.cursor_position().is_some_and(|(x, y)| {
                                (base.position.0..base.position.0 + base.size.0).contains(&x)
                                    && (base.position.1..base.position.1 + base.size.1).contains(&y)
                            });
                        let tip = click_through_window(
                            self.click_through_position,
                            hovered,
                            client,
                            scale,
                        );
                        if hovered != overlay.click_through_hovered {
                            overlay.click_through_hovered = hovered;
                            let _ =
                                overlay
                                    .window
                                    .request_inner_size(winit::dpi::PhysicalSize::new(
                                        tip.size.0 as u32,
                                        tip.size.1 as u32,
                                    ));
                            let position = PhysicalPosition::new(tip.position.0, tip.position.1);
                            overlay.window.set_outer_position(position);
                            overlay.last_position = Some(position);
                        }
                        click_through_tip = click_through::ClickThroughTip {
                            button_origin: egui::vec2(
                                (tip.button_origin.0 as f64 / scale) as f32,
                                (tip.button_origin.1 as f64 / scale) as f32,
                            ),
                            above: tip.above,
                        };
                    }
                    // Ce que la bande Récap sait d'elle-même par l'hôte (2026-09-17) — voir
                    // `main.rs`, même calcul.
                    let recap_chrome = panels::recap::RecapChrome {
                        locked: self.recap_locked,
                        actions_below: overlay.kind == OverlayKind::Recap && {
                            let outer = overlay.window.outer_size();
                            let (client, band) =
                                RecapAnchor::new(None, overlay.window.scale_factor()).geometry(
                                    overlay.game_rect,
                                    outer.width as i32,
                                    outer.height as i32,
                                );
                            recap_placement::actions_below(self.recap_position, client, band)
                        },
                    };
                    // Le chrome du panneau Combat — voir `main.rs::App::redraw`.
                    let combat_chrome = panels::combat::CombatChrome {
                        locked: self.combat_locked,
                        moved: self.combat_position_y.is_some(),
                        collapsed: self.combat_collapsed,
                    };
                    // **Les réglages du volet « Paramètres » de la Carte** — voir
                    // `main.rs::App::redraw` : pris à neuf à chaque frame, la Carte n'a pas de
                    // brouillon.
                    let mut card_settings = (overlay.kind == OverlayKind::Login).then(|| {
                        use panels::notifications::ToastClose as _;
                        let alerts = self.alert_profile.load();
                        let alerts = alerts.as_ref().as_ref();
                        let resume = self.recap_session.resume_settings();
                        panels::login::CardSettings {
                            recap: self.features.recap,
                            recap_duration: self.features.recap_cells.duration,
                            recap_fights: self.features.recap_cells.fights,
                            recap_challenges: self.features.recap_cells.challenges,
                            recap_resume: resume.enabled,
                            recap_resume_minutes: resume.minutes,
                            combat: self.features.combat,
                            spells: self.features.spells,
                            combat_always_visible: self.combat_always_visible,
                            combat_on_right: self.combat_on_right,
                            turn_notification: self.turn_notification,
                            turn_notification_muted: self.turn_notification_muted,
                            suivi_muted: self.alert_mutes.suivi,
                            suivi_auto_close: !self.countdown_toast.manual_close,
                            suivi_seconds: self.countdown_toast.duration_seconds,
                            suivi_remove_on_complete: self.completion.remove,
                            suivi_completion_animation: self.completion.animate,
                            alerts_available: alerts.is_some(),
                            alerts_auto_close: alerts.map(|p| !p.manual_close()).unwrap_or(true),
                            alerts_seconds: alerts.map(|p| p.duration_seconds()).unwrap_or(6.0),
                            chat_muted: self.alert_mutes.chat,
                            chat_auto_close: !self.chat_toast.manual_close,
                            chat_seconds: self.chat_toast.duration_seconds,
                            volumes: self.alert_volumes,
                            start_with_os: overlay_ui::autostart::is_enabled(),
                            log_path: self.log_path.display().to_string(),
                            verbose_log: self.verbose_log,
                        }
                    });
                    // La vue de la session du Récap — voir `main.rs`.
                    let recap_view = panels::recap::RecapView {
                        totals: self.recap_session.totals(&snapshot.totals),
                        uptime: self.recap_session.uptime(),
                        started_at: self.recap_session.started_at_local(),
                        resumed: self.recap_session.resumed(),
                    };
                    // L'état de la mise à jour, copié dans la fenêtre qui l'affiche AVANT chaque rendu
                    // (jamais figé à l'ouverture, voir `OptionsModalState::update`).
                    let update_status = self.update_status.load();
                    if let Some(state) = overlay.login_state.as_mut() {
                        // **Le plancher de la recherche** — voir
                        // `panels::login::LoginState::check_floor_until`.
                        if state.check_floor_until.is_some_and(|until| now < until) {
                            if !matches!(state.update, UpdateStatus::Checking) {
                                state.update = UpdateStatus::Checking;
                            }
                        } else {
                            state.check_floor_until = None;
                            if state.update != **update_status {
                                state.update = (**update_status).clone();
                            }
                        }
                    }
                    if let Some(state) = overlay.options_state.as_mut() {
                        state.update = (**update_status).clone();
                    }
                    // Voir `RenderContent::veiled` : la fenêtre Options rattachée à un client
                    // couvre sa fenêtre de jeu et la voile ; détachée, elle est à la taille de
                    // la modale.
                    let veiled = overlay.kind == OverlayKind::Options && !overlay.is_detached();
                    // Le suivi des quêtes — voir `main.rs::App::redraw`.
                    let roster_guard = self.roster_draft.load();
                    let quest_content = if overlay.kind == OverlayKind::Quest {
                        self.quest
                            .host
                            .view(
                                overlay_engine::QuestIndex::embedded(),
                                (**roster_guard).as_ref(),
                                &overlay.character_name,
                            )
                            .map(|view| render_content::QuestContent {
                                view,
                                chrome: panels::quest_overlay::QuestChrome {
                                    locked: self.quest.locked,
                                    compact: self.quest.compact,
                                    moved: self.quest.position.is_some(),
                                },
                            })
                    } else {
                        None
                    };
                    let (repaint_delay, outcome) = render(
                        &mut overlay.gpu,
                        &overlay.window,
                        event_loop,
                        RenderContent {
                            kind: overlay.kind,
                            fight,
                            portraits: &overlay.portraits,
                            combat_frame: &overlay.combat_frame,
                            icons: &overlay.icons,
                            avatars: overlay.avatars.as_ref(),
                            game_servers: &game_servers,
                            combat_side: &mut overlay.combat_side,
                            combat_metric: &mut overlay.combat_metric,
                            watchlist,
                            watchlist_enabled: self.features.suivi,
                            spells_enabled: self.features.spells_visible(),
                            combat_on_right: self.combat_on_right,
                            combat_chrome,
                            watchlist_selection: &mut self.watchlist_selection,
                            watchlist_completions: &self.watchlist_completions,
                            watchlist_counter_edit: self.watchlist_counter_edit.as_mut(),
                            watchlist_toast,
                            catalog: &catalog,
                            remote_icons: &self.remote_icons,
                            remote_icon_textures: &mut overlay.remote_icon_textures,
                            interactive,
                            shortcuts: self.hotkeys.bindings(),
                            now,
                            recap_cells: self.features.recap_cells,
                            recap: &recap_view,
                            recap_chrome,
                            watchlist_chrome: panels::watchlist::WatchlistChrome {
                                vertical: self.watchlist_vertical,
                                moved: self.watchlist_position.is_some(),
                                side: watchlist_plan.map(|plan| plan.side).unwrap_or_default(),
                                flipped: watchlist_plan.is_some_and(|plan| plan.flipped),
                            },
                            watchlist_base: watchlist_plan.and_then(|plan| plan.base),
                            click_through_tip,
                            options: overlay.options_state.as_mut(),
                            veiled,
                            login: overlay.login_state.as_mut(),
                            card_settings: card_settings.as_mut(),
                            history: if overlay.kind == OverlayKind::History {
                                self.history.as_mut()
                            } else {
                                None
                            },
                            quest: quest_content,
                        },
                    );
                    drop(roster_guard);
                    // Le panneau des quêtes — voir `main.rs::App::redraw`, même mécanique ;
                    // `request_inner_size` asynchrone comme pour la bande Récap.
                    if overlay.kind == OverlayKind::Quest {
                        if let Some(height) = outcome.quest_height {
                            if overlay.last_recap_height != Some(height)
                                && self.quest_drag.is_none()
                            {
                                let _ = overlay.window.request_inner_size(
                                    winit::dpi::LogicalSize::new(
                                        panels::quest_overlay::WIDTH as f64,
                                        height as f64,
                                    ),
                                );
                                overlay.last_recap_height = Some(height);
                                overlay.window.request_redraw();
                            }
                        }
                        let scale = overlay.window.scale_factor();
                        let outer = overlay.window.outer_size();
                        let client = client_area(overlay.game_rect);
                        let band =
                            quest_placement::band(outer.width as i32, outer.height as i32, scale);
                        let physical = |pos: egui::Pos2| {
                            (
                                (pos.x as f64 * scale).round() as i32,
                                (pos.y as f64 * scale).round() as i32,
                            )
                        };
                        let mut place = |position: Option<(i32, i32)>| {
                            let (x, y) = quest_placement::window_position(position, client, band);
                            let posed = PhysicalPosition::new(x, y);
                            if overlay.last_position != Some(posed) {
                                overlay.window.set_outer_position(posed);
                                overlay.last_position = Some(posed);
                            }
                        };
                        match outcome.quest_drag {
                            panels::drag::PanelDrag::None => {}
                            panels::drag::PanelDrag::Started(pos) => {
                                self.quest_drag = Some(RecapDragState {
                                    window: id,
                                    grab: physical(pos),
                                });
                            }
                            panels::drag::PanelDrag::Moved => {
                                if let Some(drag) = self.quest_drag.filter(|drag| drag.window == id)
                                {
                                    if let Some(cursor) = self.game_window.cursor_position() {
                                        let offset = quest_placement::drag_offset(
                                            cursor, drag.grab, client, band,
                                        );
                                        if self.quest.position != Some(offset) {
                                            self.quest.position = Some(offset);
                                            place(Some(offset));
                                        }
                                    }
                                }
                            }
                            panels::drag::PanelDrag::Released => {
                                if self.quest_drag.is_some_and(|drag| drag.window == id) {
                                    self.quest_drag = None;
                                    self.quest.position = self.quest.position.and_then(|offset| {
                                        quest_placement::snap(offset, client, band)
                                    });
                                    place(self.quest.position);
                                    persist_quest = true;
                                    match self.quest.position {
                                        Some((x, y)) => {
                                            tracing::info!("[quêtes] panneau posé en {x} / {y}.")
                                        }
                                        None => tracing::info!(
                                            "[quêtes] panneau revenu à son emplacement d'origine."
                                        ),
                                    }
                                }
                            }
                        }
                        if outcome.quest_toggle_lock {
                            self.quest.locked = !self.quest.locked;
                            persist_quest = true;
                        }
                        if !outcome.quest_actions.is_empty() {
                            if self.quest.apply_actions(&outcome.quest_actions) {
                                persist_quest = true;
                            }
                            quest_changed = true;
                        }
                        if outcome.quest_restore_requested {
                            post_redraw = PostRedraw::OpenResetConfirm(
                                this_game_window,
                                this_game_rect,
                                ResetTarget::QuestPosition,
                            );
                        }
                    }
                    // Bloc Récap : retaillé à la hauteur qu'il vient de mesurer — voir
                    // `main.rs`, même mécanique. Sous X11, `request_inner_size` est asynchrone :
                    // le `Resized` qui suit reconfigure la surface lui-même.
                    if overlay.kind == OverlayKind::Recap {
                        if let Some(height) = outcome.recap_height {
                            // Jamais pendant qu'on la tient — voir `main.rs`, même raison.
                            if overlay.last_recap_height != Some(height)
                                && self.recap_drag.is_none()
                            {
                                let _ = overlay.window.request_inner_size(
                                    winit::dpi::LogicalSize::new(
                                        panels::recap::WIDTH as f64,
                                        height as f64
                                            + render_content::RECAP_TOOLTIP_RESERVE as f64
                                            + render_content::RECAP_ACTIONS_RESERVE as f64,
                                    ),
                                );
                                overlay.last_recap_height = Some(height);
                                overlay.window.request_redraw();
                            }
                        }
                        // **La bande saisie à la souris** (2026-09-17) — voir
                        // `main.rs::App::redraw`, même calcul au pixel près : la position visée
                        // vaut « le curseur à l'écran, moins le point par lequel on tient la
                        // bande », sans rien accumuler d'une frame à l'autre.
                        let scale = overlay.window.scale_factor();
                        let outer = overlay.window.outer_size();
                        let (client, band) = RecapAnchor::new(None, scale).geometry(
                            overlay.game_rect,
                            outer.width as i32,
                            outer.height as i32,
                        );
                        let physical = |pos: egui::Pos2| {
                            (
                                (pos.x as f64 * scale).round() as i32,
                                (pos.y as f64 * scale).round() as i32,
                            )
                        };
                        let mut place = |position: Option<(i32, i32)>| {
                            let (x, y) = recap_placement::window_position(position, client, band);
                            let posed = PhysicalPosition::new(x, y);
                            if overlay.last_position != Some(posed) {
                                overlay.window.set_outer_position(posed);
                                overlay.last_position = Some(posed);
                            }
                        };
                        match outcome.recap_drag {
                            panels::recap::RecapDrag::None => {}
                            panels::recap::RecapDrag::Started(pos) => {
                                self.recap_drag = Some(RecapDragState {
                                    window: id,
                                    grab: physical(pos),
                                });
                            }
                            // Le curseur vient du serveur X11 (`QueryPointer` sur la racine), et
                            // non d'egui, dont la position est mesurée depuis le coin de cette
                            // fenêtre-ci : s'en servir pour la déplacer reboucle et la fait
                            // vibrer (voir `recap_placement::drag_offset`). Requête illisible :
                            // la bande reste où elle est.
                            panels::recap::RecapDrag::Moved => {
                                if let Some(drag) = self.recap_drag.filter(|drag| drag.window == id)
                                {
                                    if let Some(cursor) = self.game_window.cursor_position() {
                                        let offset = recap_placement::drag_offset(
                                            cursor, drag.grab, client, band,
                                        );
                                        if self.recap_position != Some(offset) {
                                            self.recap_position = Some(offset);
                                            place(Some(offset));
                                        }
                                    }
                                }
                            }
                            panels::recap::RecapDrag::Released => {
                                if self.recap_drag.is_some_and(|drag| drag.window == id) {
                                    self.recap_drag = None;
                                    self.recap_position =
                                        self.recap_position.and_then(recap_placement::snap);
                                    place(self.recap_position);
                                    persist_recap_position = true;
                                    match self.recap_position {
                                        Some((x, y)) => {
                                            tracing::info!("[recap] bande posée en {x} / {y}.")
                                        }
                                        None => tracing::info!(
                                            "[recap] bande revenue à son emplacement d'origine."
                                        ),
                                    }
                                }
                            }
                        }
                    }
                    // **Le bouton œil saisi à la souris** (2026-09-28) — voir
                    // `main.rs::App::redraw`, même calcul au pixel près que la bande Récap.
                    if overlay.kind == OverlayKind::ClickThrough {
                        let scale = overlay.window.scale_factor();
                        let client = client_area(overlay.game_rect);
                        let side = click_through_window(None, false, client, scale).size;
                        let physical = |pos: egui::Pos2| {
                            (
                                (pos.x as f64 * scale).round() as i32,
                                (pos.y as f64 * scale).round() as i32,
                            )
                        };
                        let mut place = |position: Option<(i32, i32)>| {
                            // Pendant le geste, la fenêtre est celle du repos : l'infobulle se
                            // referme, et c'est la section que le point de saisie tient.
                            let tip = click_through_window(position, false, client, scale);
                            if overlay.click_through_hovered {
                                overlay.click_through_hovered = false;
                                let _ = overlay.window.request_inner_size(
                                    winit::dpi::PhysicalSize::new(
                                        tip.size.0 as u32,
                                        tip.size.1 as u32,
                                    ),
                                );
                            }
                            let posed = PhysicalPosition::new(tip.position.0, tip.position.1);
                            if overlay.last_position != Some(posed) {
                                overlay.window.set_outer_position(posed);
                                overlay.last_position = Some(posed);
                            }
                        };
                        match outcome.click_through_drag {
                            panels::drag::PanelDrag::None => {}
                            panels::drag::PanelDrag::Started(pos) => {
                                self.click_through_drag = Some(RecapDragState {
                                    window: id,
                                    grab: physical(pos),
                                });
                            }
                            panels::drag::PanelDrag::Moved => {
                                if let Some(drag) =
                                    self.click_through_drag.filter(|drag| drag.window == id)
                                {
                                    if let Some(cursor) = self.game_window.cursor_position() {
                                        let offset = click_through_placement::drag_offset(
                                            cursor, drag.grab, client, side,
                                        );
                                        if self.click_through_position != Some(offset) {
                                            self.click_through_position = Some(offset);
                                            place(Some(offset));
                                        }
                                    }
                                }
                            }
                            panels::drag::PanelDrag::Released => {
                                if self
                                    .click_through_drag
                                    .is_some_and(|drag| drag.window == id)
                                {
                                    self.click_through_drag = None;
                                    self.click_through_position = self
                                        .click_through_position
                                        .and_then(click_through_placement::snap);
                                    place(self.click_through_position);
                                    persist_click_through_position = true;
                                    match self.click_through_position {
                                        Some((x, y)) => tracing::info!(
                                            "[bascule] bouton œil posé en {x} / {y}."
                                        ),
                                        None => tracing::info!(
                                            "[bascule] bouton œil revenu à son emplacement d'origine."
                                        ),
                                    }
                                }
                            }
                        }
                    }
                    // **Le bandeau Suivi saisi par sa poignée** (2026-09-28) — voir
                    // `main.rs::App::redraw`, même calcul au pixel près.
                    if overlay.kind == OverlayKind::Watchlist {
                        if let Some(plan) = overlay.watchlist_plan {
                            let scale = overlay.window.scale_factor();
                            let client = client_area(overlay.game_rect);
                            let state = overlay.watchlist_state.unwrap_or_default();
                            let physical = |pos: egui::Pos2| {
                                (
                                    (pos.x as f64 * scale).round() as i32,
                                    (pos.y as f64 * scale).round() as i32,
                                )
                            };
                            let mut place = |position: Option<(i32, i32)>| {
                                let plan =
                                    watchlist_placement::plan(state, position, client, scale);
                                overlay.watchlist_plan = Some(plan);
                                let posed = PhysicalPosition::new(plan.position.0, plan.position.1);
                                if overlay.last_position != Some(posed) {
                                    overlay.window.set_outer_position(posed);
                                    overlay.last_position = Some(posed);
                                }
                            };
                            match outcome.watchlist_drag {
                                panels::drag::PanelDrag::None => {}
                                panels::drag::PanelDrag::Started(pos) => {
                                    self.watchlist_drag = Some(RecapDragState {
                                        window: id,
                                        grab: physical(pos),
                                    });
                                }
                                panels::drag::PanelDrag::Moved => {
                                    if let Some(drag) =
                                        self.watchlist_drag.filter(|drag| drag.window == id)
                                    {
                                        if let Some(cursor) = self.game_window.cursor_position() {
                                            let offset = watchlist_placement::drag_offset(
                                                cursor, drag.grab, client, plan.strip,
                                            );
                                            if self.watchlist_position != Some(offset) {
                                                self.watchlist_position = Some(offset);
                                                place(Some(offset));
                                            }
                                        }
                                    }
                                }
                                panels::drag::PanelDrag::Released => {
                                    if self.watchlist_drag.is_some_and(|drag| drag.window == id) {
                                        self.watchlist_drag = None;
                                        self.watchlist_position =
                                            self.watchlist_position.and_then(|offset| {
                                                watchlist_placement::snap(
                                                    offset, client, plan.strip,
                                                )
                                            });
                                        place(self.watchlist_position);
                                        persist_watchlist = true;
                                        match self.watchlist_position {
                                            Some((x, y)) => tracing::info!(
                                                "[suivi] bandeau posé en {x} / {y}."
                                            ),
                                            None => tracing::info!(
                                                "[suivi] bandeau revenu à son emplacement d'origine."
                                            ),
                                        }
                                    }
                                }
                            }
                        }
                        // L'icône d'orientation : bascule immédiate et persistée, sans
                        // confirmation — un second clic la défait.
                        if outcome.watchlist_toggle_orientation {
                            self.watchlist_vertical = !self.watchlist_vertical;
                            persist_watchlist = true;
                            tracing::info!(
                                "[suivi] bandeau {}.",
                                if self.watchlist_vertical {
                                    "vertical"
                                } else {
                                    "horizontal"
                                }
                            );
                        }
                    }
                    // **Le panneau Combat saisi par sa poignée latérale** (2026-09-17) — voir
                    // `main.rs::App::redraw`, même calcul au pixel près, en une seule dimension :
                    // seule la hauteur bouge.
                    if overlay.kind == OverlayKind::Combat {
                        // Le côté est copié AVANT la fermeture qui pose la fenêtre : elle ne
                        // doit rien garder de `self`, dont d'autres champs changent juste après
                        // (la hauteur, l'état du glissement).
                        let on_right = self.combat_on_right;
                        let scale = overlay.window.scale_factor();
                        let outer = overlay.window.outer_size();
                        let (client, panel) = CombatAnchor::new(on_right, None, scale).geometry(
                            overlay.game_rect,
                            outer.width as i32,
                            outer.height as i32,
                        );
                        let mut place = |offset: Option<i32>| {
                            let (x, y) =
                                combat_placement::window_position(offset, on_right, client, panel);
                            let posed = PhysicalPosition::new(x, y);
                            if overlay.last_position != Some(posed) {
                                overlay.window.set_outer_position(posed);
                                overlay.last_position = Some(posed);
                            }
                        };
                        match outcome.combat_drag {
                            panels::drag::PanelDrag::None => {}
                            panels::drag::PanelDrag::Started(pos) => {
                                self.combat_drag = Some(CombatDragState {
                                    window: id,
                                    grab_y: (pos.y as f64 * scale).round() as i32,
                                });
                            }
                            panels::drag::PanelDrag::Moved => {
                                if let Some(drag) =
                                    self.combat_drag.filter(|drag| drag.window == id)
                                {
                                    if let Some((_, cursor_y)) = self.game_window.cursor_position()
                                    {
                                        let offset = combat_placement::drag_offset(
                                            cursor_y,
                                            drag.grab_y,
                                            client,
                                            panel,
                                        );
                                        if self.combat_position_y != Some(offset) {
                                            self.combat_position_y = Some(offset);
                                            place(Some(offset));
                                        }
                                    }
                                }
                            }
                            panels::drag::PanelDrag::Released => {
                                if self.combat_drag.is_some_and(|drag| drag.window == id) {
                                    self.combat_drag = None;
                                    self.combat_position_y =
                                        self.combat_position_y.and_then(|offset| {
                                            combat_placement::snap(offset, client, panel)
                                        });
                                    place(self.combat_position_y);
                                    persist_combat_position = true;
                                    match self.combat_position_y {
                                        Some(y) => tracing::info!(
                                            "[combat] panneau posé à la hauteur {y}."
                                        ),
                                        None => tracing::info!(
                                            "[combat] panneau revenu à sa hauteur d'origine."
                                        ),
                                    }
                                }
                            }
                        }
                    }
                    // Fenêtre d'historique : déplacée par sa bannière, retaillée par ses bords —
                    // sans décorations, ce sont les seuls moyens —, fermée par sa croix. Voir
                    // `main.rs`, même bloc ; sous X11, les deux gestes passent la main au
                    // gestionnaire de fenêtres (`_NET_WM_MOVERESIZE`), et le `Resized` qui suit
                    // reconfigure la surface (voir plus haut).
                    if overlay.kind == OverlayKind::History {
                        if outcome.drag_window {
                            if let Err(err) = overlay.window.drag_window() {
                                tracing::warn!("[historique] déplacement refusé : {err}");
                            }
                        }
                        if let Some(direction) = outcome.resize_window {
                            if let Err(err) = overlay
                                .window
                                .drag_resize_window(winit_resize_direction(direction))
                            {
                                tracing::warn!("[historique] redimensionnement refusé : {err}");
                            }
                        }
                        if outcome.close_history {
                            post_redraw = PostRedraw::CloseHistory;
                        }
                    }
                    // Fenêtre de connexion : retaillée à la hauteur de la carte et recentrée —
                    // voir `main.rs`. Sous X11, `request_inner_size` est asynchrone (le
                    // `Resized` qui suit reconfigure la surface, voir plus haut) : le décalage de
                    // recentrage se calcule donc sur les hauteurs LOGIQUES demandées, pas sur
                    // `outer_size` qui n'a pas encore bougé.
                    if overlay.kind == OverlayKind::Login {
                        if let Some(height) = outcome.login_height {
                            if overlay.last_login_height != Some(height) {
                                let previous = overlay.last_login_height.unwrap_or(height);
                                let _ = overlay.window.request_inner_size(
                                    winit::dpi::LogicalSize::new(
                                        login::WINDOW_WIDTH as f64,
                                        height as f64,
                                    ),
                                );
                                if let Ok(position) = overlay.window.outer_position() {
                                    let shift =
                                        ((height - previous) as f64 * overlay.window.scale_factor()
                                            / 2.0)
                                            .round() as i32;
                                    overlay.window.set_outer_position(PhysicalPosition::new(
                                        position.x,
                                        position.y - shift,
                                    ));
                                }
                                overlay.last_login_height = Some(height);
                                overlay.window.request_redraw();
                            }
                        }
                        if outcome.drag_window {
                            if let Err(err) = overlay.window.drag_window() {
                                tracing::warn!(
                                    "[connexion] déplacement de la fenêtre refusé : {err}"
                                );
                            }
                        }
                        if outcome.retry_update {
                            post_redraw = PostRedraw::RetryUpdate;
                        }
                        // Écran de mise à jour manuelle — voir `main.rs`.
                        if outcome.check_update {
                            post_redraw = PostRedraw::CheckUpdate;
                        }
                        if outcome.install_update {
                            post_redraw = PostRedraw::StartManualUpdate;
                        }
                        if outcome.close_update {
                            post_redraw = PostRedraw::CloseManualUpdate;
                        }
                        // Le volet « Paramètres » de la Carte — voir `main.rs`.
                        if outcome.settings_changed {
                            if let Some(settings) = card_settings.take() {
                                post_redraw = PostRedraw::ApplyCardSettings(Box::new(settings));
                            }
                        }
                        if outcome.browse_log_path {
                            post_redraw = PostRedraw::BrowseOptions;
                        }
                        if let Some(sound) = outcome.test_sound {
                            post_redraw = PostRedraw::TestCardSound(sound);
                        }
                        if outcome.close_login_window {
                            post_redraw = PostRedraw::CloseCard;
                        }
                    }
                    if outcome.close_toast {
                        self.watchlist_toast.store(Arc::new(None));
                    }
                    // Carte d'alerte de chat cliquée — voir `main.rs`.
                    if let Some(author) = outcome.whisper_to {
                        post_redraw = PostRedraw::Whisper(author);
                    }
                    // Suppression groupée demandée depuis le bandeau : même chemin que la
                    // validation de l'onglet « Suivi » — seules les DÉFINITIONS partent, le moteur
                    // garde ses compteurs et réplique au compte de lui-même (voir
                    // `EngineCommand::SetWatchlistDefinitions`). L'`ArcSwap` local n'est pas touché
                    // ici : c'est le moteur qui republie la liste, compteurs vivants compris.
                    if let Some(edition) = outcome.watchlist_edit {
                        tracing::info!(
                            entry_count = edition.definitions.len(),
                            geste = edition.reason.label(),
                            "[bandeau] définitions modifiées"
                        );
                        let _ = self
                            .settings_tx
                            .send(EngineCommand::SetWatchlistDefinitions {
                                definitions: edition.definitions,
                                // Le bandeau n'a pas de brouillon : une entrée qu'il retire disparaît de la
                                // liste dans la foulée, son compteur part avec elle (rien à oublier en plus),
                                // et il ne peut en recréer aucune.
                                retirees: Vec::new(),
                            });
                    }
                    if outcome.open_watchlist {
                        post_redraw = PostRedraw::OpenOptions(
                            this_game_window,
                            this_game_rect,
                            options_modal::OptionsTab::Suivi,
                        );
                    }
                    if outcome.open_options {
                        post_redraw = PostRedraw::OpenOptions(
                            this_game_window,
                            this_game_rect,
                            options_modal::OptionsTab::Parametres,
                        );
                    }
                    // L'ouverture de page est faite ICI, par l'hôte, jamais par le panneau qui l'a
                    // demandée : voir `RenderOutcome::open_url`. `open::that` est best-effort, comme
                    // partout ailleurs — un navigateur qui ne s'ouvre pas ne fait rien planter.
                    if let Some(url) = &outcome.open_url {
                        let _ = open::that(url);
                    }
                    if outcome.open_history {
                        launch_history_process("bouton Détails");
                    }
                    // Crayon d'une tuile (2026-10-05) — voir `main.rs`.
                    if let Some(entry) = outcome.watchlist_edit_requested {
                        post_redraw = PostRedraw::OpenWatchlistCounterEdit(
                            this_game_window,
                            this_game_rect,
                            entry,
                        );
                    }
                    // Remise à zéro du Récap (2026-09-17) — voir `main.rs`.
                    if outcome.recap_reset_requested {
                        post_redraw = PostRedraw::OpenResetConfirm(
                            this_game_window,
                            this_game_rect,
                            ResetTarget::RecapSession,
                        );
                    }
                    // Le glyphe de replacement du bandeau Suivi (2026-09-28) — voir `main.rs`.
                    if outcome.watchlist_restore_requested {
                        post_redraw = PostRedraw::OpenResetConfirm(
                            this_game_window,
                            this_game_rect,
                            ResetTarget::WatchlistPosition,
                        );
                    }
                    // Le cadenas : bascule immédiate et persistée, sans confirmation — rien ne
                    // se perd, et le glyphe montre aussitôt l'état obtenu.
                    if outcome.recap_toggle_lock {
                        post_redraw = PostRedraw::ToggleRecapLock;
                    }
                    // Les deux mêmes commandes pour le panneau Combat (2026-09-17).
                    if outcome.combat_restore_requested {
                        post_redraw = PostRedraw::OpenResetConfirm(
                            this_game_window,
                            this_game_rect,
                            ResetTarget::CombatPosition,
                        );
                    }
                    if outcome.combat_toggle_lock {
                        post_redraw = PostRedraw::ToggleCombatLock;
                    }
                    if outcome.combat_toggle_collapsed {
                        post_redraw = PostRedraw::ToggleCombatCollapsed;
                    }
                    // Le bouton œil (2026-09-28) — voir `main.rs`.
                    if outcome.toggle_interactive {
                        post_redraw = PostRedraw::ToggleInteractive;
                    }
                    if let OverlayKind::ResetConfirm(target) = overlay_kind {
                        match outcome.reset_choice {
                            overlay_ui::design::ConfirmChoice::Pending => {}
                            overlay_ui::design::ConfirmChoice::Yes => {
                                post_redraw = PostRedraw::AnswerResetConfirm(target, true)
                            }
                            overlay_ui::design::ConfirmChoice::No => {
                                post_redraw = PostRedraw::AnswerResetConfirm(target, false)
                            }
                        }
                    }
                    match outcome.options_action {
                        OptionsModalAction::None => {}
                        OptionsModalAction::Cancel => post_redraw = PostRedraw::CloseOptions,
                        OptionsModalAction::Browse => post_redraw = PostRedraw::BrowseOptions,
                        OptionsModalAction::Validate(commit) => {
                            post_redraw = PostRedraw::ValidateOptions(commit)
                        }
                        // Les sons d'essai se jouent par le même chemin qu'en jeu — c'est tout
                        // l'intérêt du bouton : entendre ce qu'on entendra — au volume du
                        // brouillon, voir `main.rs`.
                        OptionsModalAction::TestAlertSound(volume) => {
                            overlay_ui::alert_sound::play(
                                overlay_ui::alert_sound::Sound::Loot,
                                volume,
                            )
                        }
                        OptionsModalAction::TestChatSound(volume) => overlay_ui::alert_sound::play(
                            overlay_ui::alert_sound::Sound::Chat,
                            volume,
                        ),
                        OptionsModalAction::TestCountdownSound(volume) => {
                            overlay_ui::alert_sound::play(
                                overlay_ui::alert_sound::Sound::Countdown,
                                volume,
                            )
                        }
                        OptionsModalAction::TestTurnSound(volume) => overlay_ui::alert_sound::play(
                            overlay_ui::alert_sound::Sound::Turn,
                            volume,
                        ),
                        OptionsModalAction::ResolveRecipe(id) => {
                            post_redraw = PostRedraw::ResolveRecipe(id)
                        }
                        OptionsModalAction::CheckUpdate => post_redraw = PostRedraw::CheckUpdate,
                        // Déjà traduite en `outcome.open_url` par `render_content` (voir la
                        // variante) ; ne parvient jamais ici.
                        OptionsModalAction::OpenUrl(_) => {}
                        OptionsModalAction::InstallUpdate => {
                            post_redraw = PostRedraw::InstallUpdate
                        }
                        OptionsModalAction::PurgeLocalData => {
                            post_redraw = PostRedraw::PurgeLocalData
                        }
                        OptionsModalAction::RecoverHistory => overlay_ui::history_recovery::start(),
                        OptionsModalAction::Quit => post_redraw = PostRedraw::Quit,
                        OptionsModalAction::Restart => post_redraw = PostRedraw::Restart,
                    }
                    overlay.next_redraw_at = (repaint_delay < std::time::Duration::from_secs(3600))
                        .then(|| std::time::Instant::now() + repaint_delay);
                }
                _ => {}
            }

            // Après la dernière ligne qui touche `overlay` — voir `main.rs`.
            if persist_recap_position
                || persist_combat_position
                || persist_click_through_position
                || persist_watchlist
                || persist_quest
            {
                self.persist_config();
            }
            if quest_changed || persist_quest {
                self.request_quest_redraw();
            }
            // Une orientation changée retaille TOUS les bandeaux, pas seulement celui qu'on vient
            // de cliquer : c'est un réglage de l'application.
            if persist_watchlist {
                self.request_watchlist_redraw();
            }

            match post_redraw {
                PostRedraw::None => {}
                PostRedraw::OpenOptions(window, rect, tab) => {
                    self.open_options_modal(event_loop, Some((window, rect)), tab)
                }
                PostRedraw::CloseOptions => self.close_options_modal(id, "Annuler"),
                PostRedraw::OpenResetConfirm(window, rect, target) => {
                    self.open_reset_confirm(event_loop, window, rect, target)
                }
                PostRedraw::AnswerResetConfirm(target, confirmed) => {
                    self.answer_reset_confirm(id, target, confirmed)
                }
                PostRedraw::OpenWatchlistCounterEdit(window, rect, entry) => {
                    self.open_watchlist_counter_edit(event_loop, window, rect, entry)
                }
                PostRedraw::ToggleRecapLock => self.toggle_recap_lock(),
                PostRedraw::ToggleCombatLock => self.toggle_combat_lock(),
                PostRedraw::ToggleCombatCollapsed => self.toggle_combat_collapsed(),
                PostRedraw::ToggleInteractive => self.toggle_interactive(),
                PostRedraw::Whisper(author) => self.whisper_from_toast(&author),
                PostRedraw::BrowseOptions => self.start_file_dialog(),
                PostRedraw::ValidateOptions(commit) => self.validate_and_commit_options(id, commit),
                PostRedraw::ResolveRecipe(item_id) => self.start_recipe_resolution(id, item_id),
                PostRedraw::CheckUpdate => {
                    tracing::info!(">>> Recherche de mise à jour (fenêtre Options).");
                    let _ = self.update_command_tx.send(UpdateCommand::Check {
                        install_if_available: false,
                    });
                }
                PostRedraw::InstallUpdate => self.request_update_install(id),
                PostRedraw::RetryUpdate => {
                    let _ = self.update_command_tx.send(UpdateCommand::Check {
                        install_if_available: true,
                    });
                }
                // Même sortie que l'entrée « Quitter » de la zone de notification — voir `main.rs`.
                PostRedraw::Quit => {
                    logging::log_session_end("Fermer l'overlay (fenêtre Options)");
                    event_loop.exit();
                }
                // Voir `main.rs::App::purge_local_data_and_quit` — même geste, même ordre : la
                // borne de fin de session d'abord (après, il n'y a plus de journal où l'écrire),
                // le récap avant le reste (son `Drop` le réécrirait), puis la sortie.
                PostRedraw::ApplyCardSettings(settings) => self.apply_card_settings(&settings),
                PostRedraw::TestCardSound(sound) => match sound {
                    panels::login::CardSound::Turn => overlay_ui::alert_sound::play_turn_alert(),
                    panels::login::CardSound::Countdown => {
                        overlay_ui::alert_sound::play_countdown_alert()
                    }
                    panels::login::CardSound::Alert => overlay_ui::alert_sound::play_loot_alert(),
                    panels::login::CardSound::Chat => overlay_ui::alert_sound::play_chat_alert(),
                },
                PostRedraw::CloseCard => {
                    tracing::info!(">>> Volet de la Carte refermé par « Retour ».");
                    self.close_card();
                }
                PostRedraw::PurgeLocalData => {
                    tracing::warn!(
                        ">>> Effacement des données locales confirmé — l'overlay efface tout ce \
                         qu'il a écrit sur cette machine, puis se ferme."
                    );
                    logging::log_session_end("Supprimer les données locales");
                    let snapshot = self.snapshot.load();
                    let _ = overlay_ui::local_data::purge_everything_before_shutdown(
                        &mut self.recap_session,
                        &snapshot.totals,
                    );
                    event_loop.exit();
                }
                // Même sortie, un process neuf en plus — voir `main.rs` et `restart::relaunch`.
                PostRedraw::Restart => match overlay_ui::restart::relaunch() {
                    Ok(()) => {
                        logging::log_session_end("Redémarrer l'overlay (fenêtre Options)");
                        event_loop.exit();
                    }
                    Err(err) => {
                        tracing::error!("[redémarrage] impossible de relancer l'overlay : {err}");
                    }
                },
                // Voir `main.rs` : même chemin que « Mettre à jour vers X » de la fenêtre
                // Options, sans fenêtre Options à refermer.
                PostRedraw::StartManualUpdate => {
                    tracing::info!(">>> Mise à jour demandée (écran de mise à jour).");
                    self.startup.set_update_blocking(true);
                    let _ = self.update_command_tx.send(UpdateCommand::Download);
                }
                PostRedraw::CloseManualUpdate => self.close_manual_update_window(event_loop),
                PostRedraw::CloseHistory => {
                    self.close_history_window();
                    // Processus d'historique : il n'existe que pour sa fenêtre.
                    if self.standalone {
                        logging::log_session_end("fenêtre d'historique fermée");
                        event_loop.exit();
                    }
                }
            }
        }

        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            // Processus d'historique : ni mise à jour, ni moteur, ni raccourcis, ni jeu à suivre —
            // seulement les redessins de sa fenêtre (voir `main.rs`, même branche).
            if self.standalone {
                self.drive_redraws(event_loop);
                return;
            }
            // Une mise à jour prête s'installe avant tout le reste — voir `main.rs`.
            self.install_update_if_ready(event_loop);
            if event_loop.exiting() {
                return;
            }
            // **Les suivis qui viennent d'aboutir**, avant tout le reste du tick : leur retrait
            // ne dépend ni d'une fenêtre visible ni d'un rendu (voir
            // `tick_watchlist_completions`).
            // **Mode veille** : plus aucune fenêtre (aucun jeu ouvert, Carte fermée), le GPU partagé
            // et l'atlas sont rendus au système — voir `overlay_ui::frame::release_shared_gpu`.
            if self.windows.is_empty() && overlay_ui::frame::release_shared_gpu() {
                tracing::info!("[veille] plus aucune fenêtre — GPU partagé libéré.");
            }
            self.tick_watchlist_completions();
            self.tick_watchlist_definitions();
            self.tick_quests();
            // Bug réel trouvé côté X11 (spike S3, 2026-09-03, voir son README « Bugs réels
            // trouvés » n°3) : `global-hotkey` (XGrabKey) remonte DEUX événements par pression
            // (`Pressed` ET `Released`), contrairement à `WM_HOTKEY` sous Windows. Filtré sur
            // `Pressed` uniquement dès l'écriture de ce binaire — jamais reproduit ici comme un
            // "nouveau" bug, le correctif est appliqué avant même le premier lancement.
            //
            // Avant de lire la file : raccourcis réservés seulement si le jeu (ou l'overlay) est
            // actif — même garde que `main.rs`, voir `shortcuts::FocusGate`.
            let focused = self.game_or_overlay_focused();
            let _ = self.hotkeys.set_game_focused(focused);
            while let Ok(event) = self.hotkey_events.try_recv() {
                if event.state != global_hotkey::HotKeyState::Pressed {
                    continue;
                }
                let Some(action) = self.hotkeys.action_for(event.id) else {
                    continue;
                };
                match action {
                    ShortcutAction::Toggle => self.toggle_interactive(),
                    ShortcutAction::WatchlistRemove => {
                        tracing::info!(
                            ">>> Supprimer ({})",
                            self.hotkeys
                                .bindings()
                                .label(ShortcutAction::WatchlistRemove)
                        );
                        self.watchlist_selection.toggle_mode();
                        // La fenêtre change de hauteur avec le mode, et rien d'autre ne la
                        // redessine : sans ce réveil, le raccourci n'aurait d'effet qu'au prochain
                        // événement venu d'ailleurs.
                        self.request_watchlist_redraw();
                    }
                    ShortcutAction::Options => {
                        tracing::info!(
                            ">>> Options ({})",
                            self.hotkeys.bindings().label(ShortcutAction::Options)
                        );
                        // Même destination que le bouton "Options" qu'il double — voir la doc de
                        // `PostRedraw::OpenOptions` (2026-09-13).
                        self.open_options_modal(
                            event_loop,
                            None,
                            options_modal::OptionsTab::Parametres,
                        );
                    }
                    ShortcutAction::InvitePartner => {
                        self.send_partner_command(ChatCommand::Invite);
                    }
                    ShortcutAction::FollowPartner => {
                        self.send_partner_command(ChatCommand::Follow);
                    }
                    ShortcutAction::Details => launch_history_process(&format!(
                        "raccourci {}",
                        self.hotkeys.bindings().label(ShortcutAction::Details)
                    )),
                    // Jamais enregistrées ici — voir `ShortcutAction::LINUX_SUPPORTED`.
                    autre => tracing::debug!(
                        ">>> Action {autre:?} sans câblage dans le binaire Linux — ignorée."
                    ),
                }
            }

            // Menu de l'icône de zone de notification — même sondage que les hotkeys.
            self.handle_tray_menu(event_loop);

            // Résultat du dialogue de fichier natif (`App::start_file_dialog`), le cas échéant —
            // sondé sans bloquer, comme `hotkey_events` ci-dessus. `try_recv` retourne `Empty`
            // tant que l'utilisateur n'a pas fini d'interagir avec le dialogue OS (peut prendre
            // plusieurs secondes) : `self.pending_dialog` n'est vidé QUE sur une réponse effective
            // (`Ok`) ou un thread mort (`Disconnected`, dialogue en échec) — jamais sur `Empty`,
            // qui doit re-sonder au prochain tour.
            if let Some(rx) = &self.pending_dialog {
                match rx.try_recv() {
                    Ok(picked) => {
                        self.pending_dialog = None;
                        if let Some(path) = picked {
                            // Même garde que "Valider" (voir `validate_and_commit_options`) :
                            // `rfd` ne filtre QUE par extension, un `.log` mal nommé doit être
                            // refusé exactement pareil qu'une saisie manuelle invalide, jamais
                            // silencieusement accepté parce qu'il vient du dialogue natif — le
                            // champ affiche quand même le chemin choisi (l'utilisateur voit ce
                            // qu'il a sélectionné) accompagné du message d'erreur, plutôt que de
                            // l'ignorer en silence.
                            let validation = discovery::validate_log_path(&path);
                            if let Some(overlay) = self
                                .windows
                                .values_mut()
                                .find(|w| w.kind == OverlayKind::Options)
                            {
                                if let Some(state) = &mut overlay.options_state {
                                    state.path_input = path.display().to_string();
                                    state.error = validation.err().map(|e| e.message().to_string());
                                }
                                overlay.window.request_redraw();
                            }
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                    Err(mpsc::TryRecvError::Disconnected) => self.pending_dialog = None,
                }
            }

            // Ingrédients d'une recette, même sondage non bloquant — voir `main.rs`.
            if let Some((window_id, rx)) = &self.pending_recipe {
                let window_id = *window_id;
                match rx.try_recv() {
                    Ok(ingredients) => {
                        self.pending_recipe = None;
                        if let Some(overlay) = self.windows.get_mut(&window_id) {
                            if let Some(state) = &mut overlay.options_state {
                                if let Some(dialogue) = state.suivi.recipe.as_mut() {
                                    dialogue.ingredients = Some(ingredients);
                                }
                            }
                            overlay.window.request_redraw();
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                    Err(mpsc::TryRecvError::Disconnected) => self.pending_recipe = None,
                }
            }

            // Fenêtre de connexion ou overlays de jeu, jamais les deux — voir `main.rs`.
            self.sync_session_windows(event_loop);
            self.sync_windows(event_loop);
            // Apparition/disparition automatique du panneau Combat — entre les deux, même ordre
            // que `main.rs` : `sync_windows` vient peut-être de créer la fenêtre, `sync_topmost`
            // doit voir son état final.
            self.sync_panel_visibility();
            self.sync_topmost();
            self.sync_hit_tests();
            self.drive_redraws(event_loop);
        }
    }

    /// Backend GPU logiciel (lavapipe/llvmpipe) — voir `spikes/s3-window-linux/README.md`
    /// §"Prérequis n°1" pour la validation complète sous Xvfb. `VULKAN | GL` plutôt qu'un seul
    /// backend forcé : sur une machine avec un vrai GPU, `wgpu` choisit le backend natif
    /// disponible ; sous Xvfb (aucun GPU réel), seul l'ICD logiciel installé (lavapipe le plus
    /// souvent) répond. Contrairement à `main.rs::init_gpu` (Windows, DX12/DirectComposition), ce
    /// choix de backend N'EST PAS partageable entre les deux binaires (voir la doc de `lib.rs`).
    ///
    /// Instance, adaptateur, device et queue : UN seul jeu pour tout le processus (voir la doc de
    /// `overlay_ui::frame::GpuShared`) — la première fenêtre les crée, les suivantes ne créent
    /// que leur surface.
    async fn init_gpu(window: Arc<Window>) -> GpuState {
        if let Some(shared) = overlay_ui::frame::shared_gpu() {
            let surface = shared
                .instance
                .create_surface(Arc::clone(&window))
                .expect("création de la surface X11");
            return finish_gpu(window, &shared, surface);
        }

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::GL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });

        let surface = instance
            .create_surface(Arc::clone(&window))
            .expect("création de la surface X11");

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                ..Default::default()
            })
            .await
            .expect(
                "aucun adaptateur Vulkan/GL compatible (voir spikes/s3-window-linux/README.md)",
            );
        tracing::info!("Adaptateur GPU : {:?}", adapter.get_info());

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("wakfu-companion-overlay-x11-device"),
                required_features: wgpu::Features::empty(),
                // Plancher `webgl2` (l'overlay ne demande rien de plus), mais avec les limites
                // de RÉSOLUTION de l'adaptateur : la swapchain de la confirmation de remise à
                // zéro couvre la fenêtre de jeu ENTIÈRE (`OverlayKind::ResetConfirm`), et
                // `downlevel_webgl2_defaults()` plafonne une texture 2D à 2048 px — un jeu en
                // 2560×1392 faisait donc paniquer `Surface::configure` au clic sur le glyphe
                // (2026-09-17). L'idiome est celui que wgpu documente sur `using_resolution`.
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
                ..Default::default()
            })
            .await
            .expect("création du device");

        let shared = overlay_ui::frame::set_shared_gpu(overlay_ui::frame::GpuShared {
            instance,
            adapter,
            device,
            queue,
        });
        finish_gpu(window, &shared, surface)
    }

    /// Partie propre à chaque fenêtre d'`init_gpu` : configure sa surface sur le device partagé
    /// et crée son contexte egui et son renderer.
    fn finish_gpu(
        window: Arc<Window>,
        shared: &overlay_ui::frame::GpuShared,
        surface: wgpu::Surface<'static>,
    ) -> GpuState {
        let overlay_ui::frame::GpuShared {
            instance,
            adapter,
            device,
            queue,
        } = shared.clone();
        let size = window.inner_size();
        // Même clamp défensif qu'à la reconfiguration (voir `reconfigure_surface` côté
        // Windows, `WindowEvent::Resized` côté Linux) : une erreur wgpu est FATALE par défaut,
        // une fenêtre plus grande que ce que le GPU accepte ne doit jamais tuer l'overlay.
        let max_dim = device.limits().max_texture_dimension_2d;
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.clamp(1, max_dim),
            height: size.height.clamp(1, max_dim),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::PreMultiplied,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);

        let egui_ctx = egui::Context::default();
        // Style partagé avec le binaire Windows ET le harnais de rendu offscreen
        // (`overlay_ui::style`, voir sa doc) — remplace un réglage local qui avait déjà divergé de
        // celui de `main.rs` (curseur "main" et design system tooltip absents ici avant ce
        // refactor, 2026-09-06).
        overlay_ui::style::apply(&egui_ctx);
        let egui_winit = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            window.as_ref(),
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        let mut egui_renderer =
            egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        // Atlas du design system : UNE texture GPU pour tout le processus, enregistrée ici par
        // chaque fenêtre (voir `frame::design_atlas_view`).
        let atlas = egui_renderer.register_native_texture(
            &device,
            &overlay_ui::frame::design_atlas_view(shared),
            wgpu::FilterMode::Linear,
        );
        overlay_ui::design::DesignSystem::install(&egui_ctx, atlas);

        GpuState {
            // Conservée pour la même raison que côté Windows (voir la doc de
            // `GpuState::instance`) même si `recreate_surface` n'est pas appelée ici — X11/EWMH
            // n'a pas de `Commit` DirectComposition séparé à rejouer, voir sa doc.
            instance,
            surface,
            device,
            queue,
            config,
            egui_ctx,
            egui_winit,
            egui_renderer,
            occluded_since: None,
            hit_region: Default::default(),
            hit_test: None,
            injected_events: Vec::new(),
            capture_to: None,
        }
    }

    /// Lance le processus d'historique (`--historique`) depuis la zone de notification, le bouton
    /// « Détails » du suivi ou son raccourci (`source`, pour le journal) — voir
    /// `main.rs::launch_history_process`, même geste. S'il tourne déjà, le
    /// nouveau processus bute sur son verrou (`single_instance::history_guard`) et s'arrête ;
    /// contrairement à Windows, la fenêtre déjà ouverte n'est PAS ramenée au premier plan
    /// (`single_instance::focus_existing_history` ne sait chercher une fenêtre par son titre que
    /// sous Windows).
    fn launch_history_process(source: &str) {
        tracing::info!(">>> Historique ({source}).");
        let exe = match env::current_exe() {
            Ok(exe) => exe,
            Err(err) => {
                tracing::warn!("[historique] exécutable introuvable : {err}");
                return;
            }
        };
        match std::process::Command::new(exe)
            .arg(update_apply::HISTORY_FLAG)
            .spawn()
        {
            // Sous Unix, un enfant jamais attendu reste zombie jusqu'à la fin de l'overlay : un
            // fil le récolte à sa sortie.
            Ok(mut child) => {
                let _ = std::thread::Builder::new()
                    .name("historique-attente".into())
                    .spawn(move || {
                        let _ = child.wait();
                    });
            }
            Err(err) => tracing::warn!("[historique] lancement refusé : {err}"),
        }
    }

    /// Ordre de priorité complet (voir `config::resolve_log_path`) : argument CLI > chemin
    /// sauvegardé par une validation précédente de la modale Options (2026-09-08) > découverte
    /// automatique. Seule la découverte automatique peut échouer complètement (aucun argument, rien
    /// en config, aucun chemin connu du système) — dans ce cas SEULEMENT, ce binaire refuse encore
    /// de démarrer sans chemin explicite : un futur lot pourrait démarrer quand même et laisser la
    /// modale Options seule responsable de fixer un premier chemin, mais ce n'est pas encore câblé
    /// ainsi (l'Engine a besoin d'un chemin dès `spawn_engine_thread`, voir `run`).
    fn resolve_path(config: &config::OverlayConfig, cli_arg: Option<PathBuf>) -> PathBuf {
        match config::resolve_log_path(cli_arg, config) {
            Some(path) => path,
            None => {
                tracing::error!("wakfu.log introuvable aux emplacements connus. Chemins essayés :");
                for candidate in discovery::candidate_paths() {
                    tracing::error!("  - {}", overlay_ingest::privacy::redact_path(&candidate));
                }
                tracing::error!(
                    "Précisez le chemin explicitement : cargo run -p overlay-ui \
                     --bin wakfu-companion-overlay-x11 -- <chemin>"
                );
                logging::log_session_end("échec de démarrage (wakfu.log introuvable)");
                std::process::exit(1);
            }
        }
    }

    pub fn run() {
        // **Une seule instance** (2026-09-23, `overlay_ui::single_instance`) : AVANT le journal,
        // qu'une seconde instance ne doit pas toucher. Le verrou vit jusqu'à la fin de `run`.
        //
        // **Processus d'historique** (`--historique`, 2026-11-27) : son propre verrou, à côté de
        // celui de l'overlay (`single_instance::history_guard`) — voir `main.rs`.
        let standalone = update_apply::parse_args(env::args().skip(1))
            .history_tab
            .is_some();
        let guard = if standalone {
            overlay_ui::single_instance::history_guard()
        } else {
            overlay_ui::single_instance::guard()
        };
        let _instance = match guard {
            overlay_ui::single_instance::Startup::Proceed(lock) => lock,
            overlay_ui::single_instance::Startup::Exit => return,
        };
        let log_dir = logging::init();
        logging::install_ctrlc_handler();
        logging::install_panic_hook();
        if let Some(dir) = &log_dir {
            tracing::info!(
                "journal de session : {}",
                overlay_ingest::privacy::redact_path(dir)
            );
            tracing::debug!(dir = %dir.display(), "dossier du journal de session");
        }

        // Référentiels de sorts (classes et monstres) construits DÈS LE DÉMARRAGE, jamais au premier
        // sort affiché en combat — décision utilisateur du 13 sept. 2026 : deux fichiers de quelques
        // centaines de Ko, très loin du budget mémoire, et aucun à-coup en jeu.
        let (class_spells, monster_spells, effects) = overlay_engine::preload_spell_indexes();
        tracing::info!("référentiels de sorts chargés : {class_spells} sorts de classe, {monster_spells} sorts de monstres, {effects} états, effets et passifs");

        // Une seule racine de dossiers depuis le 2026-09-19 (constat C13) : sous Linux les deux
        // se confondent et l'appel ne fait rien, mais l'ordre reste le même que sous Windows.
        config::migrate_legacy_root();
        let saved_config = config::load();
        // **Journal détaillé**, dès que la config est lue (constat C6 de `docs/analyse-rgpd.md`) :
        // `logging::init` démarre toujours au niveau ordinaire — c'est le défaut voulu, rien de
        // personnel dans le fichier tant que rien n'a été demandé — et c'est ici, et seulement si
        // la case est cochée, que les `debug!` s'ouvrent.
        logging::set_verbose(saved_config.verbose_log);

        // `--updated-from X` (relance après une mise à jour, voir `overlay_sync::update::apply`)

        // n'est pas un chemin de log : les arguments sont triés avant de résoudre le fichier.

        let cli = update_apply::parse_args(env::args().skip(1));

        if let Some(from) = &cli.updated_from {
            tracing::info!(
                "[mise à jour] mis à jour {from} → {} — nettoyage du dossier de mise à jour.",
                build_info::VERSION
            );

            update_apply::cleanup(&overlay_sync::update::updates_dir());
        }

        // Le processus d'historique ne lit pas `wakfu.log` : il s'ouvre aussi sans le jeu installé.
        let log_path = if standalone {
            PathBuf::new()
        } else {
            resolve_path(&saved_config, cli.log_path)
        };
        let snapshot = Arc::new(ArcSwap::from_pointee(SessionSnapshot::default()));
        let watchlist = Arc::new(ArcSwap::from_pointee(Vec::<WatchlistEntry>::new()));
        let watchlist_toast = Arc::new(ArcSwap::from_pointee(None::<WatchlistToast>));
        let catalog = Arc::new(ArcSwap::from_pointee(CatalogIndex::default()));
        let dungeons = Arc::new(ArcSwap::from_pointee(DungeonIndex::default()));
        let alert_profile: SharedAlertProfile = Arc::new(ArcSwap::from_pointee(None));
        let chat_filters: SharedChatFilters = Arc::new(ArcSwap::from_pointee(None));
        let roster_draft: SharedRosterDraft = Arc::new(ArcSwap::from_pointee(None));
        let game_servers: Arc<ArcSwap<GameServers>> =
            Arc::new(ArcSwap::from_pointee(GameServers::embedded()));
        // Publié par le thread Engine pour la surveillance de tour — sans effet sous X11 pour
        // l'instant (voir `turn_notification`), mais le thread l'attend.
        let roster: overlay_ui::engine_thread::SharedRoster = Arc::new(ArcSwap::from_pointee(None));
        let startup = Arc::new(StartupProgress::new());
        let update_status = Arc::new(ArcSwap::from_pointee(UpdateStatus::Idle));

        let game_window = GameWindowTracker::connect()
            .expect("connexion X11 pour la découverte de fenêtres ($DISPLAY défini ?)");

        let event_loop = EventLoop::<UserEvent>::with_user_event()
            .with_x11()
            .build()
            .expect("création de l'event loop");
        let proxy = event_loop.create_proxy();
        // Les mêmes threads de fond que Windows (`overlay_ui::background`, 2026-09-14) :
        // référentiel embarqué, historique, mise à jour, icônes réseau.
        let (settings_tx, settings_rx) = mpsc::channel();
        // Processus d'historique : ni session, ni mise à jour, ni moteur — seul le référentiel
        // (les noms d'objets et de donjons de l'historique) démarre.
        let full_session = !standalone;
        // Voir `main.rs` : l'ingestion attend la recopie des réglages d'une session d'une version
        // antérieure, tant que `local-settings.json` n'existe pas.
        let await_account_settings = full_session
            && !overlay_engine::local_settings::default_path().exists()
            && overlay_ui::background::legacy_session_pending();
        if full_session {
            overlay_ui::history_recovery::connect_engine(settings_tx.clone());
            spawn_legacy_session_thread(settings_tx.clone());
        }
        spawn_referentiel_thread(
            Arc::clone(&catalog),
            Arc::clone(&dungeons),
            Arc::clone(&startup),
            proxy.clone(),
        );
        // Mise à jour automatique (2026-09-15, `docs/plan-mise-a-jour.md` §7) : la vérification part
        // tout de suite, derrière l'écran de chargement ; avec « Installer automatiquement » coché,
        // une version plus récente est installée avant d'ouvrir le moindre overlay de jeu.
        let (update_command_tx, update_command_rx) = mpsc::channel();
        if full_session {
            spawn_update_thread(
                Arc::clone(&update_status),
                Arc::clone(&startup),
                update_command_rx,
                proxy.clone(),
            );
            let _ = update_command_tx.send(UpdateCommand::Check {
                install_if_available: saved_config.auto_update,
            });
        }
        let remote_icons = RemoteIconStore::spawn(proxy.clone());
        // **Le canal des complétions** (2026-09-17) — voir `engine_thread::WatchlistCompleted` sur
        // pourquoi un canal et pas un `ArcSwap` : une complétion perdue est une entrée jamais retirée.
        let (completions_tx, completions_rx) = mpsc::channel();
        let (watchlist_definitions_tx, watchlist_definitions_rx) = mpsc::channel();
        // Le suivi des quêtes — voir `main.rs`.
        let (quests_tx, quests_rx) = mpsc::channel();
        let history_tx =
            full_session.then(|| spawn_history_thread(Arc::clone(&catalog), Arc::clone(&dungeons)));
        let mut quest = QuestRuntime::new(
            saved_config.quest_position(),
            saved_config.quest_locked,
            saved_config.quest_compact,
        );
        quest.bursts = Some(quests_rx);
        quest.history = history_tx.clone();
        QuestRuntime::preload_icons(&remote_icons);
        if let Some(history_tx) = history_tx {
            spawn_engine_thread(
                log_path.clone(),
                EngineHandles {
                    snapshot: Arc::clone(&snapshot),
                    watchlist: Arc::clone(&watchlist),
                    watchlist_toast: Arc::clone(&watchlist_toast),
                    completions: completions_tx,
                    watchlist_definitions: watchlist_definitions_tx,
                    watchlist_group: saved_config
                        .watchlist_groups
                        .effective_active(saved_config.suivi_groups_enabled)
                        .to_string(),
                    watchlist_initial: saved_config.watchlist_groups.definitions(
                        saved_config
                            .watchlist_groups
                            .effective_active(saved_config.suivi_groups_enabled),
                    ),
                    alert_profile: Arc::clone(&alert_profile),
                    chat_filters: Arc::clone(&chat_filters),
                    roster,
                    roster_draft: Arc::clone(&roster_draft),
                    catalog: Arc::clone(&catalog),
                    dungeons: Arc::clone(&dungeons),
                    startup: Arc::clone(&startup),
                    history: history_tx,
                    quests: quests_tx,
                    await_account_settings,
                },
                proxy,
                settings_rx,
            );
        }
        // Les réglages de la carte de chat sont locaux : le moteur les reçoit d'ici. Les
        // interrupteurs de fonctionnalité aussi — voir `main.rs` pour pourquoi cet envoi ne peut
        // pas attendre la première validation de la fenêtre Options.
        let _ = settings_tx.send(EngineCommand::SetChatToast(saved_config.chat_toast()));
        let _ = settings_tx.send(EngineCommand::SetCountdownToast(
            saved_config.countdown_toast(),
        ));
        let _ = settings_tx.send(EngineCommand::SetFeatures(saved_config.features()));
        // Les sourdines de même — voir `main.rs`.
        let _ = settings_tx.send(EngineCommand::SetAlertMutes(saved_config.alert_mutes()));
        // Le suivi des objets récupérés de l'HDV aussi : sans cet envoi, le moteur partirait sur
        // son défaut (décoché) malgré une case cochée à la session précédente.
        let _ = settings_tx.send(EngineCommand::SetTrackHdvRetrievals(
            saved_config.suivi_track_hdv_retrievals,
        ));
        // Les volumes — voir `main.rs`.
        overlay_ui::alert_sound::set_volumes(saved_config.alert_volumes());

        event_loop.set_control_flow(ControlFlow::Wait);
        let mut app = App::new(AppState {
            log_path,
            combat_always_visible: saved_config.combat_always_visible,
            combat_on_right: saved_config.combat_on_right,
            combat_position_y: saved_config.combat_position_y,
            combat_locked: saved_config.combat_locked,
            combat_collapsed: saved_config.combat_collapsed,
            turn_notification: saved_config.turn_notification,
            turn_notification_muted: saved_config.turn_notification_muted,
            features: saved_config.features(),
            alert_mutes: saved_config.alert_mutes(),
            alert_volumes: saved_config.alert_volumes(),
            chat_toast: saved_config.chat_toast(),
            countdown_toast: saved_config.countdown_toast(),
            completion: saved_config.completion(),
            completions_rx,
            watchlist_definitions_rx,
            watchlist_groups: saved_config.watchlist_groups.clone(),
            suivi_groups_enabled: saved_config.suivi_groups_enabled,
            suivi_track_hdv_retrievals: saved_config.suivi_track_hdv_retrievals,
            // Voir `main.rs` : à côté des combats en cours.
            recap_session: RecapSession::load(
                overlay_engine::fight_store::default_store_dir().join(recap_session::FILE_NAME),
                saved_config.recap_resume(),
                std::time::SystemTime::now(),
            ),
            recap_position: saved_config.recap_position(),
            click_through_position: saved_config.click_through_position(),
            quest,
            watchlist_position: saved_config.watchlist_position(),
            watchlist_vertical: saved_config.watchlist_vertical,
            recap_locked: saved_config.recap_locked,
            shortcuts: saved_config.shortcuts(),
            snapshot,
            watchlist,
            watchlist_toast,
            catalog,
            dungeons,
            remote_icons,
            startup,
            update_status,
            update_command_tx,
            auto_update: saved_config.auto_update,
            verbose_log: saved_config.verbose_log,
            alert_profile,
            chat_filters,
            roster_draft,
            game_servers,
            game_window,
            settings_tx,
        });
        app.history_on_start = cli.history_tab;
        if standalone {
            // Les raccourcis globaux appartiennent à l'overlay — voir `main.rs`.
            app.hotkeys.suspend();
            app.standalone = true;
        }
        event_loop.run_app(&mut app).expect("boucle d'événements");
    }
}
