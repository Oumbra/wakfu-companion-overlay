//! Thread Engine (§3 du plan) — voir la doc de `lib.rs` pour pourquoi ce module est partagé entre
//! les deux binaires (`main.rs` Windows, `bin/wakfu-companion-overlay-x11.rs` Linux) : rien ici ne
//! dépend de l'OS.
//!
//! **Réglages locaux** (2026-11-29) : roster, profil d'alertes et recherches de chat sont lus au
//! démarrage dans `local-settings.json` (`overlay_engine::local_settings`) et réécrits à chaque
//! validation des Options ; la liste suivie part du groupe actif de `config.toml`
//! (`EngineHandles::watchlist_initial`). Plus rien ne descend du compte web, sauf une recopie
//! unique de ses réglages tant que `local-settings.json` n'existe pas ([`AccountSettingsImport`]).
//!
//! Lit `wakfu.log` en continu, alimente `overlay-engine`, publie chaque nouveau `SessionSnapshot`
//! par `ArcSwap` et réveille le thread principal. Ne rappelle jamais l'UI directement — l'UI ne
//! lit que la dernière valeur publiée (§3 : « zéro verrou sur le chemin de rendu »). Un seul
//! thread/`Engine` pour toutes les fenêtres overlay : `wakfu.log` est partagé par tous les clients,
//! `SessionSnapshot::fights` porte déjà tous les combats simultanés.

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;

use arc_swap::ArcSwap;
use crossbeam_channel::RecvTimeoutError;
use overlay_engine::local_settings::{self, LocalSettings};
use overlay_engine::{
    CatalogIndex, DungeonIndex, Engine, SessionSnapshot, WatchlistAlertReason, WatchlistEntry,
    WatchlistKind,
};
use winit::event_loop::EventLoopProxy;

use crate::alert_sound;
use crate::panels;
use crate::panels::chat_tab::ChatToastSettings;
use crate::panels::feature_switch::FeatureToggles;
use crate::panels::notifications::{AlertMutes, ToastClose};
use crate::panels::suivi_tab::CountdownToastSettings;
use crate::panels::watchlist::{WatchlistToast, WatchlistToastReason};
use crate::render_content::UserEvent;

/// **Ce que la recopie des réglages du compte web a donné** — porté par
/// [`EngineCommand::AccountSettings`] (2026-11-29, `docs/plan-historique-local.md` §9).
///
/// Roster, profil d'alertes et recherches de chat ne vivaient que sur le compte. Ils sont recopiés
/// une fois en local (`background::import_account_settings`), tant que `local-settings.json`
/// n'existe pas, par l'une des deux seules connexions qui restent : la session d'une version
/// antérieure retrouvée au démarrage (`background::spawn_legacy_session_thread`), ou le bouton
/// « Récupérer mon historique en ligne » (`history_recovery`). Ensuite, plus rien n'est lu au
/// compte.
// `Imported` pèse quelques centaines d'octets là où les autres variantes n'en font aucun : clippy
// propose de le boxer. Ce message part au plus une fois par lancement : l'écart est assumé.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum AccountSettingsImport {
    /// Les réglages sont déjà locaux : rien à recopier.
    AlreadyLocal,
    /// Recopiés du compte : le moteur les applique et les enregistre. `watchlist` est la liste
    /// suivie du compte — déjà recopiée dans `config.toml` par les versions précédentes, elle ne
    /// remplace la liste locale que si elle n'est pas vide.
    Imported {
        settings: LocalSettings,
        watchlist: Vec<WatchlistEntry>,
    },
    /// Le site ne sert plus la route : les réglages en vigueur (défauts) sont enregistrés, pour
    /// ne plus jamais redemander.
    Unavailable,
    /// Échec passager (réseau, serveur) ou session refusée : rien n'est enregistré, la prochaine
    /// connexion réessaiera.
    Failed,
}

/// Message transmis au thread Engine.
// `AccountSettingsImport` pèse quelques centaines d'octets là où la plupart des variantes en font
// 32 : clippy propose de le boxer. Ce canal porte des GESTES D'UTILISATEUR — un réglage changé
// dans la modale, une recopie unique — quelques messages par session, jamais une boucle chaude.
// L'écart est assumé, pas ignoré.
#[allow(clippy::large_enum_variant)]
pub enum EngineCommand {
    /// **Résultat de la recopie des réglages du compte** ([`AccountSettingsImport`]). Le premier
    /// libère l'ingestion de `wakfu.log` si elle attendait cette recopie (voir
    /// `EngineHandles::await_account_settings`).
    AccountSettings(AccountSettingsImport),
    /// Nouveau chemin de `wakfu.log` à suivre, choisi par l'utilisateur via la modale Options
    /// (2026-09-08, §5.1/§9 du plan) — voir `panels::options_modal`. Traité en respawnant SEULEMENT
    /// le watcher (`overlay_ingest::watcher::spawn`) sur le nouveau chemin, jamais en recréant
    /// l'`Engine` : le rattrapage `is_initial_load=true` d'un tailer flambant neuf resynchronise
    /// déjà le PARSER (§5.3 du plan — vrai à CHAQUE rattrapage, rotation ou changement de chemin,
    /// pas seulement au premier), et conserver le roster/watchlist/sound_items déjà appliqués évite
    /// de perdre la configuration du compte lié pour un simple changement d'emplacement de fichier.
    /// `state` (combats/totaux Rust) suit alors la même règle que pour une rotation classique —
    /// écart déjà assumé et documenté au §5.3, pas une régression propre à ce nouveau cas.
    ChangeLogPath(PathBuf),
    /// **Rafraîchissement complet du flux de log** (2026-09-17) — relit `wakfu.log` depuis sa
    /// première ligne et reconstruit la session à partir de ce qu'il contient, SANS changer de
    /// fichier ni redémarrer le processus.
    ///
    /// **Pourquoi elle existe.** Retour utilisateur : le panneau Combat se fige en plein combat —
    /// plus un dégât, plus une armure, plus un soin qui monte — alors que ses boutons répondent
    /// encore. Un panneau qui répond mais n'avance plus désigne un flux d'ingestion arrêté, pas un
    /// rendu bloqué : le thread de rendu lit le dernier `SessionSnapshot` publié, il redessine donc
    /// parfaitement un état qui, lui, ne bouge plus. Les deux causes possibles sont le tailer (un
    /// `poll()` qui ne rend plus rien de neuf — handle perdu, rotation mal vue, inode réutilisé) et
    /// le parser (chaque lot rejeté par QuickJS, voir la branche d'erreur de la boucle d'ingestion,
    /// qui abandonne les lignes sans publier). Cette commande répare les deux d'un coup : tailer
    /// neuf, parser réinitialisé par le rattrapage, session reconstruite depuis le fichier.
    ///
    /// **Déclenchée à la main** (`ShortcutAction::Refresh`, Windows seulement — le bouton
    /// « Rafraîchir le panneau de combat » de la fenêtre Options a été retiré le 2026-09-18)
    /// **ou automatiquement** par le chien de garde d'ingestion — voir [`IngestWatchdog`], seul
    /// déclencheur sous Linux.
    ///
    /// Mécanique identique à [`Self::ChangeLogPath`] sur le même chemin (`forget_session` +
    /// watcher respawné), à une différence près : la publication du snapshot est SUSPENDUE le temps
    /// de la relecture (voir `resync_in_flight` dans la boucle), pour que le panneau garde son
    /// contenu jusqu'au basculement au lieu de se vider puis de se remplir sous les yeux.
    ResyncLog,
    /// **La dernière fenêtre de jeu vient de se fermer** (2026-09-18) — envoyée par l'hôte au
    /// passage « au moins un client » → « aucun » de son scan (`sync_windows`), jamais tant qu'un
    /// client reste ouvert. Le moteur en profite pour supprimer du disque les combats en cours
    /// abandonnés (`Engine::prune_stale_fights`) : plus de client, plus de combat qui puisse se
    /// terminer, et un fichier `fight-*.json` qui n'a pas bougé depuis plus d'une journée garde
    /// pour rien les noms de ses combattants (`docs/analyse-rgpd.md` §3.3).
    GameClosed,
    /// Profil d'alerte validé depuis l'onglet « Alertes » de la fenêtre Options (2026-09-12) —
    /// liste d'objets à son activé ET réglages du toast.
    ///
    /// Appliqué tout de suite, pour que la prochaine alerte obéisse, et enregistré dans les
    /// réglages locaux (`local-settings.json`).
    SetAlertProfile(overlay_engine::AlertProfile),
    /// Définitions suivies validées depuis l'onglet « Suivi » de la fenêtre Options (2026-09-13) —
    /// nom, genre, mode et cible de chaque entrée.
    ///
    /// **Les compteurs n'y sont pas**, et c'est délibéré : le brouillon a été pris à l'ouverture de
    /// la fenêtre, un objet ramassé depuis y serait resté à sa valeur d'alors. Le moteur garde donc
    /// les siens — voir `WatchlistState::apply_definitions`. La liste est gardée par l'hôte, dans
    /// le groupe actif de `config.toml` (voir `WatchlistDefinitions`).
    SetWatchlistDefinitions {
        definitions: Vec<WatchlistEntry>,
        /// Les entrées que l'édition a RETIRÉES — vide pour un geste qui ne peut rien recréer
        /// (retrait groupé ou déplacement depuis le bandeau : la liste part telle qu'elle doit
        /// être, dans la foulée du geste).
        ///
        /// Une entrée qui y figure ET revient dans `definitions` a été supprimée puis recréée
        /// pendant la même édition : son compteur ne la suit pas (voir
        /// `WatchlistState::apply_definitions`).
        retirees: Vec<WatchlistEntry>,
    },
    /// **Compteur d'une entrée suivie posé à la main** (2026-10-05) — la validation de la modale
    /// d'édition d'une tuile du bandeau (`panels::counter_edit`). Le moteur borne la valeur à
    /// l'échelle du mode (voir `WatchlistState::set_counter`) ; la définition ne bouge pas. La
    /// réinitialisation passe par là aussi : c'est la valeur de départ, posée dans la modale.
    ///
    /// L'entrée est désignée par son identité (nom et genre), jamais par son rang : entre
    /// l'ouverture et la validation, la liste a pu changer. Une entrée qui n'existe plus ne fait
    /// rien. Comme un ramassage, la nouvelle valeur est persistée localement.
    SetWatchlistCounter {
        name: String,
        kind: WatchlistKind,
        count: i64,
    },
    /// **Bascule sur un autre groupe d'éléments suivis** (2026-09-30) — la validation de l'onglet
    /// Suivi quand le groupe affiché change, ou la case « Activer les groupes » décochée (retour au
    /// groupe par défaut). Les compteurs du groupe quitté sont gelés, ceux du groupe rejoint
    /// reprennent où ils en étaient. Voir
    /// `WatchlistState::switch_group`.
    SwitchWatchlistGroup {
        group: String,
        definitions: Vec<WatchlistEntry>,
    },
    /// **Nouvelles définitions d'un groupe INACTIF** (2026-09-30) — ses compteurs gelés sont
    /// recalés comme ceux du groupe vivant le seraient (voir `WatchlistState::redefine_group`).
    RedefineWatchlistGroup {
        group: String,
        before: Vec<WatchlistEntry>,
        after: Vec<WatchlistEntry>,
        retirees: Vec<WatchlistEntry>,
    },
    /// **Un groupe supprimé** (2026-09-30) — ses compteurs gelés sont effacés du disque.
    ForgetWatchlistGroup(String),
    /// Recherches de chat validées depuis l'onglet « Chat » (2026-09-13) — même principe que
    /// `SetAlertProfile` : appliquées tout de suite et enregistrées dans les réglages locaux.
    SetChatFilters(Vec<overlay_engine::ChatFilter>),
    /// Réglages de la carte d'alerte de chat (durée, fermeture manuelle) — locaux à la machine
    /// (voir `config::OverlayConfig`), envoyés au démarrage puis à chaque validation de l'onglet.
    SetChatToast(ChatToastSettings),
    /// **Le roster validé depuis l'onglet « Personnages »** (2026-09-16) — même principe que
    /// `SetChatFilters` : appliqué tout de suite (le combat en cours reconnaît aussitôt un
    /// personnage déclaré) et enregistré dans les réglages locaux.
    SetRoster(overlay_engine::Roster),
    /// Réglages de la carte de **décompte arrivé à zéro** (durée, fermeture manuelle) — locaux à
    /// la machine comme [`Self::SetChatToast`], envoyés au démarrage puis à chaque validation de
    /// la fenêtre Options (section « Suivi » de l'onglet « Paramètres », 2026-09-16).
    ///
    /// Avant cette commande, la carte du décompte prenait la durée du **profil d'alertes de
    /// ramassage** : les deux alertes partageaient un seul réglage.
    SetCountdownToast(CountdownToastSettings),
    /// **Les trois interrupteurs de fonctionnalité** — cases « Activer le suivi » / « Activer les
    /// alertes » / « Activer la recherche » (`panels::feature_switch`, 2026-09-15). Locaux à la
    /// machine comme `SetChatToast`, envoyés au démarrage puis à chaque validation de la fenêtre
    /// Options.
    ///
    /// **Ce qu'ils coupent ici, et ce qu'ils ne coupent pas** : ce thread cesse de jouer le son et
    /// d'afficher la carte des alertes concernées. Il continue en revanche à les DRAINER du moteur
    /// (voir la boucle d'ingestion) et le moteur continue à compter et à suivre —
    /// une fonctionnalité coupée met son bruit en sourdine, elle ne fait perdre ni un ramassage ni
    /// un compteur. Recocher la case retrouve donc tout en l'état, sans rattrapage ni relecture du
    /// log ; en échange, les alertes survenues pendant la coupure sont perdues, ce qui est
    /// exactement ce qu'on demande en coupant.
    SetFeatures(FeatureToggles),
    /// **Les deux sourdines** — cases « Couper le son des notifications » des onglets « Suivi » et
    /// « Chat » (`panels::notifications`, 2026-09-15). Locales à la machine comme `SetFeatures`,
    /// envoyées au démarrage puis à chaque validation de la fenêtre Options.
    ///
    /// **Ce qu'elles coupent, et ce qu'elles ne coupent pas** : ce thread cesse de JOUER LE SON de
    /// l'alerte concernée, et continue d'afficher sa carte par-dessus le jeu. C'est là toute la
    /// différence avec [`Self::SetFeatures`], qui coupe les deux canaux à la fois.
    SetAlertMutes(AlertMutes),
    /// **Compter au Suivi les objets récupérés de l'Hôtel de vente** — case « Activer la prise en compte des
    /// invendus de l'hôtel de vente » de la section « Suivi » des Paramètres
    /// (2026-10-05). Locale à la machine comme `SetFeatures`, envoyée au démarrage puis à chaque
    /// validation de la fenêtre Options. Contrairement aux interrupteurs, elle agit sur le MOTEUR
    /// (`overlay_engine::Engine::set_track_hdv_retrievals`) : un retrait ignoré ne fait pas
    /// bouger le compteur, il n'est pas seulement passé sous silence.
    SetTrackHdvRetrievals(bool),
}

/// **Chien de garde de l'ingestion** (2026-09-17) — ce qui décide qu'un panneau Combat figé doit
/// être resynchronisé tout seul, sans que l'utilisateur ait à demander quoi que ce soit.
///
/// **Le signal retenu n'est PAS « les chiffres du combat n'ont pas bougé ».** Un combat au tour par
/// tour passe des dizaines de secondes sans un seul dégât (un allié qui réfléchit, un tour de
/// déplacement), et un chien de garde qui prendrait ce calme pour une panne relancerait une
/// relecture complète en plein combat pour rien. Le signal est l'écart entre ce que le JEU a écrit
/// et ce que l'overlay a digéré : `wakfu.log` a grossi, et aucun lot n'a été appliqué depuis
/// [`STALL_TIMEOUT`]. Le jeu parle, l'overlay n'entend plus — c'est une panne, quel que soit le
/// contenu des lignes manquées.
///
/// Ce que ce signal couvre, et qui sont exactement les deux causes possibles du symptôme décrit par
/// l'utilisateur (voir [`EngineCommand::ResyncLog`]) :
///
/// - **le tailer ne livre plus** — plus aucun lot n'arrive sur le canal alors que le fichier
///   grossit (handle perdu, rotation mal vue, inode réutilisé) ;
/// - **le parser rejette tout** — les lots arrivent mais `Engine::ingest_batch` échoue à chaque
///   fois, la boucle d'ingestion abandonne alors les lignes SANS publier de snapshot (voir sa
///   branche d'erreur). D'où `note_applied`, appelé au succès seulement : un lot rejeté ne compte
///   pas comme un progrès.
///
/// Ce qu'il ne déclenche JAMAIS : une resynchronisation quand le fichier n'a pas bougé
/// (`known_len`). Client fermé, joueur à l'arrêt, log en pause — il n'y a alors rien à rattraper,
/// et relire le fichier ne produirait que du travail inutile.
struct IngestWatchdog {
    /// Dernier progrès CONSTATÉ : lot appliqué avec succès, ou resynchronisation déclenchée (qui
    /// vaut progrès — c'est ce qui borne la cadence, voir [`RESYNC_COOLDOWN`]).
    last_progress: std::time::Instant,
    /// Taille de `wakfu.log` au moment de ce progrès. Une taille INCHANGÉE depuis vaut « le jeu
    /// n'a rien écrit » ; on compare donc l'inégalité, pas la croissance : une rotation fait
    /// retomber la taille, et c'est tout autant un fichier à relire.
    known_len: u64,
    /// Fin de la période de grâce qui suit une resynchronisation — `None` tant qu'aucune n'a eu
    /// lieu. Une relecture complète coûte le fichier entier repassé dans QuickJS : si la panne
    /// résiste, mieux vaut réessayer toutes les [`RESYNC_COOLDOWN`] que toutes les
    /// [`STALL_TIMEOUT`].
    quiet_until: Option<std::time::Instant>,
}

/// Silence toléré avant de conclure au blocage — le jeu a écrit, rien n'a été digéré depuis ce
/// délai.
///
/// **Pourquoi huit secondes.** Il faut laisser passer sans faux positif : le débounce du watcher
/// (100 ms) plus son repli périodique (1 s), une ligne encore incomplète en fin de fichier (le
/// tailer garde le reliquat et ne publie rien tant que le `\n` n'est pas arrivé — la taille, elle,
/// a déjà grossi), et l'ingestion d'un gros lot qui occupe ce thread un instant. Huit secondes
/// couvrent tout cela avec de la marge ; c'est aussi, du point de vue du joueur, le moment où un
/// panneau figé en plein combat commence à se voir.
const STALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

/// Période de grâce après une resynchronisation automatique — voir [`IngestWatchdog::quiet_until`].
const RESYNC_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30);

/// Garde-fou de la publication suspendue pendant une relecture — voir `resync_in_flight` dans la
/// boucle d'ingestion. Large : relire un `wakfu.log` de 80 000 lignes coûte ~3 s au débit mesuré du
/// spike S2 (~28 000 lignes/s, §5.5 du plan), et ce délai n'a à jouer que si la fin du rattrapage
/// n'était jamais constatée — jamais dans le cas nominal.
const RESYNC_PUBLISH_DEADLINE: std::time::Duration = std::time::Duration::from_secs(20);

impl IngestWatchdog {
    /// `len` est la taille de `wakfu.log` au démarrage — **pas zéro** : un fichier déjà volumineux
    /// dont le tailer ne sortirait aucune ligne complète (une seule ligne encore en cours
    /// d'écriture, par exemple) passerait sinon pour un flux bloqué dès la huitième seconde, et
    /// se ferait relire pour rien.
    fn new(now: std::time::Instant, len: u64) -> Self {
        Self {
            last_progress: now,
            known_len: len,
            quiet_until: None,
        }
    }

    /// Un lot vient d'être appliqué : le flux vit. `len` est la taille du fichier constatée à cet
    /// instant — voir [`Self::known_len`].
    fn note_applied(&mut self, now: std::time::Instant, len: u64) {
        self.last_progress = now;
        self.known_len = len;
    }

    /// Une resynchronisation vient d'être déclenchée (à la main ou par ce chien de garde) : elle
    /// vaut progrès, et ouvre la période de grâce.
    fn note_resync(&mut self, now: std::time::Instant, len: u64) {
        self.last_progress = now;
        self.known_len = len;
        self.quiet_until = Some(now + RESYNC_COOLDOWN);
    }

    /// `true` si l'ingestion est bloquée et qu'une resynchronisation est due. `len` rend la taille
    /// ACTUELLE de `wakfu.log`, ou `None` s'il est introuvable/illisible — ce qui n'est jamais un
    /// blocage (§5.1 du plan : l'absence du fichier n'est pas une erreur).
    ///
    /// **Paresseux exprès** : `len` n'est appelé qu'une fois les deux conditions de temps
    /// franchies, jamais à chaque tour de boucle — voir [`log_len`].
    fn is_stalled(&self, now: std::time::Instant, len: impl FnOnce() -> Option<u64>) -> bool {
        if self.quiet_until.is_some_and(|until| now < until) {
            return false;
        }
        if now.duration_since(self.last_progress) < STALL_TIMEOUT {
            return false;
        }
        len().is_some_and(|len| len != self.known_len)
    }
}

/// **Une relecture en cours** — l'état que porte `resync_in_flight` dans la boucle d'ingestion.
struct ResyncInFlight {
    /// Garde-fou : passé cet instant, l'état reconstruit est publié quoi qu'il arrive.
    deadline: std::time::Instant,
    /// `true` dès qu'un lot du rattrapage est arrivé.
    ///
    /// Tant qu'il est `false`, un silence du watcher ne prouve RIEN : le tailer n'a peut-être pas
    /// encore fini son premier `poll()` sur le fichier qu'on vient de lui donner. Publier là
    /// publierait la session tout juste oubliée, c'est-à-dire viderait le panneau — précisément ce
    /// que la suspension existe pour éviter.
    saw_batch: bool,
}

/// Taille de `wakfu.log`, ou `None` s'il est introuvable/illisible — voir
/// [`IngestWatchdog::is_stalled`]. Un `stat` par tour de boucle serait cinq par seconde pour rien :
/// l'appelant ne le demande qu'une fois le délai de blocage dépassé.
fn log_len(path: &std::path::Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|meta| meta.len())
}

/// L'instant où une carte réglée LOCALEMENT doit disparaître — le pendant de [`toast_deadline`]
/// pour les réglages qui ne descendent pas du compte : la carte de chat
/// (`panels::chat_tab::ChatToastSettings`) et celle du décompte à zéro
/// (`panels::suivi_tab::CountdownToastSettings`).
///
/// Générique sur [`ToastClose`], le trait que la fenêtre Options utilise déjà pour peindre les
/// trois lignes « Fermeture automatique » : les deux types bornent leur durée eux-mêmes, il n'y a
/// rien à revalider ici.
fn local_toast_deadline<T: ToastClose>(
    created_at: std::time::Instant,
    settings: &T,
) -> Option<std::time::Instant> {
    if settings.manual_close() {
        return None;
    }
    Some(created_at + std::time::Duration::from_secs_f32(settings.duration_seconds()))
}

/// L'instant où un toast doit disparaître, d'après le profil d'alerte — `None` quand le compte a
/// demandé une fermeture manuelle.
///
/// La durée est déjà bornée par `AlertProfile` (0,5 à 30 s) : rien à revalider ici.
fn toast_deadline(
    created_at: std::time::Instant,
    profile: &overlay_engine::AlertProfile,
) -> Option<std::time::Instant> {
    if profile.manual_close {
        return None;
    }
    Some(created_at + std::time::Duration::from_secs_f32(profile.duration_seconds))
}

/// Regroupe les `Arc<ArcSwap<_>>` partagés avec le reste de l'app que le thread Engine consomme —
/// factorisé pour que `spawn_engine_thread` reste sous la limite `clippy::too_many_arguments`.
/// Le profil d'alerte, partagé entre le thread Engine (qui le publie) et l'hôte (qui ouvre la
/// fenêtre Options).
///
/// `None` tant que le thread Engine n'a pas lu les réglages locaux — en pratique, quelques
/// millisecondes après le démarrage.
pub type SharedAlertProfile = Arc<ArcSwap<Option<overlay_engine::AlertProfile>>>;

/// Les recherches de chat, partagées de la même façon que [`SharedAlertProfile`] : `None` tant
/// que les réglages locaux ne sont pas lus, `Some` ensuite — même vide.
/// L'hôte les lit à l'ouverture de la fenêtre Options, pour en faire le brouillon de l'onglet
/// « Chat ».
pub type SharedChatFilters = Arc<ArcSwap<Option<Vec<overlay_engine::ChatFilter>>>>;
/// Le roster, publié par le thread Engine comme les filtres de chat — la surveillance de tour
/// (`turn_watch`) y lit les personnages du compte de jeu de chaque fenêtre (titulaire + héros).
pub type SharedRoster = Arc<ArcSwap<Option<overlay_engine::RosterIndex>>>;
/// **Le même roster, sous sa forme éditable** — ce que l'onglet « Personnages » prend en brouillon
/// à l'ouverture de la fenêtre Options (2026-09-16). Publié en même temps que [`SharedRoster`],
/// donc jamais désynchronisé de lui ; distinct parce que l'index de lecture jette
/// l'identité des comptes, que l'écriture ne peut pas se permettre de perdre (voir
/// `overlay_engine::roster`, doc de module).
pub type SharedRosterDraft = Arc<ArcSwap<Option<overlay_engine::Roster>>>;

/// **Un suivi vient d'aboutir** — annoncé par le thread Engine à l'hôte, qui décide ce qu'il en
/// fait (2026-09-17).
///
/// Un canal plutôt qu'un `ArcSwap` comme le toast, et la différence est essentielle : un toast
/// peut être écrasé par le suivant sans dommage — on n'en montre qu'un à la fois — là où une
/// complétion **perdue serait une entrée jamais retirée**.
///
/// **Envoyé même Suivi coupé**, contrairement au toast et au son : décision utilisateur du
/// 2026-09-17, « le retrait est une conséquence du seuil, pas de l'animation ». Le moteur compte
/// de toute façon quand la fonctionnalité est éteinte (voir `EngineCommand::SetFeatures`) ; ce qui
/// s'éteint est l'affichage, pas le comptage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchlistCompleted {
    /// La clé de l'entrée, telle que la bande et l'onglet « Suivi » la désignent
    /// (`panels::suivi_tab::key_of`).
    pub key: String,
    /// Le nom, pour le journal — l'hôte ne peint rien avec.
    pub name: String,
}

/// **Les définitions vivantes du Suivi viennent de changer** (2026-09-30) — liste recopiée du
/// compte, validation de l'onglet Suivi, geste du bandeau, retrait d'un élément complété, changement de
/// groupe. L'hôte recopie `entries` dans le groupe `group` de sa configuration locale : c'est ce
/// qui garde les groupes d'éléments suivis (`config::WatchlistGroupsConfig`) d'accord avec ce qui
/// est affiché, quel que soit le chemin par lequel la liste a bougé.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchlistDefinitions {
    pub group: String,
    pub entries: Vec<WatchlistEntry>,
}

pub struct EngineHandles {
    pub snapshot: Arc<ArcSwap<SessionSnapshot>>,
    pub watchlist: Arc<ArcSwap<Vec<WatchlistEntry>>>,
    pub watchlist_toast: Arc<ArcSwap<Option<WatchlistToast>>>,
    /// Par où les complétions remontent à l'hôte — voir [`WatchlistCompleted`]. Le `Receiver`
    /// correspondant est sondé à chaque tick de la boucle d'événements, pas au rendu : une fenêtre
    /// masquée doit retirer ses entrées comme une fenêtre visible.
    pub completions: mpsc::Sender<WatchlistCompleted>,
    /// Par où les définitions vivantes du Suivi remontent à l'hôte — voir
    /// [`WatchlistDefinitions`].
    pub watchlist_definitions: mpsc::Sender<WatchlistDefinitions>,
    /// Le groupe d'éléments suivis actif au démarrage (`config::OverlayConfig::active_watchlist_group`)
    /// — posé sur le moteur avant sa liste, pour qu'elle retrouve les compteurs de CE groupe.
    pub watchlist_group: String,
    /// Les définitions de ce groupe, lues dans `config.toml` — la liste suivie au démarrage.
    /// `None` si le groupe n'y est pas encore (installation neuve).
    pub watchlist_initial: Option<Vec<WatchlistEntry>>,
    pub catalog: Arc<ArcSwap<CatalogIndex>>,
    /// Référentiel des donjons (L5, §7.1 du plan) — voir le thread Référentiel. Contrairement au
    /// catalogue, aucun panneau ne le consomme directement : seul l'Engine s'en sert, pour
    /// rattacher les combats de donjon.
    pub dungeons: Arc<ArcSwap<DungeonIndex>>,
    /// Publié par ce thread, qui tient les réglages locaux. L'hôte le lit à l'ouverture de la
    /// fenêtre Options, pour en faire le brouillon de l'onglet « Alertes ».
    pub alert_profile: SharedAlertProfile,
    /// Publié par ce thread comme `alert_profile`, pour l'onglet « Chat ».
    pub chat_filters: SharedChatFilters,
    /// Publié par ce thread comme `alert_profile`, pour la surveillance de tour.
    pub roster: SharedRoster,
    /// Publié par ce thread comme `roster`, pour l'onglet « Personnages ».
    pub roster_draft: SharedRosterDraft,
    /// Avancement du démarrage (voir `crate::startup`) : ce thread y marque la fin du rattrapage
    /// initial de `wakfu.log` — au premier silence du watcher (200 ms sans lot), ou au premier lot
    /// qui n'est plus étiqueté `is_initial_load`. Le watcher pousse les lots du rattrapage d'un
    /// trait (voir `overlay_ingest::watcher::run`), un silence en marque donc la fin — et un
    /// fichier vide ou absent ne bloque rien.
    pub startup: Arc<crate::startup::StartupProgress>,
    /// Vers le thread Historique (`background::spawn_history_thread`) : chaque lot d'événements
    /// d'historique y part — sans condition de compte, l'historique local est celui du poste.
    pub history: mpsc::Sender<Vec<overlay_engine::SyncEvent>>,
    /// Les rafales de réussites de quêtes (2026-11-30) — l'hôte les attribue
    /// (`quest_host::QuestHost::apply_burst`), sondé à chaque tick comme `completions`.
    pub quests: mpsc::Sender<overlay_engine::QuestBurst>,
    /// **L'ingestion attend la recopie des réglages du compte** — vrai seulement au premier
    /// lancement d'une version sans connexion persistante sur un poste qui avait un compte lié :
    /// une session est restée dans le trousseau et `local-settings.json` n'existe pas encore
    /// (calculé par l'hôte). Voir `deferred_batches` ; jamais plus de
    /// [`ACCOUNT_SETTINGS_WAIT`].
    pub await_account_settings: bool,
}

/// Attente maximale de la recopie des réglages du compte avant d'ingérer quand même (voir
/// `EngineHandles::await_account_settings`) : hors ligne ou serveur lent, l'overlay ne reste
/// jamais muet. Le roster manquera alors au rattrapage, comme avant la recopie.
pub const ACCOUNT_SETTINGS_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Où le thread Engine publie les réglages locaux — voir [`apply_local_settings`].
struct LocalSettingsOut<'a> {
    roster: &'a SharedRoster,
    roster_draft: &'a SharedRosterDraft,
    alert_profile: &'a SharedAlertProfile,
    chat_filters: &'a SharedChatFilters,
}

/// Applique les réglages locaux au moteur et les publie pour l'hôte (fenêtre Options, surveillance
/// de tour).
fn apply_local_settings(engine: &mut Engine, local: &LocalSettings, out: &LocalSettingsOut<'_>) {
    let index = local.roster_index();
    out.roster.store(Arc::new(Some(index.clone())));
    out.roster_draft.store(Arc::new(Some(local.roster.clone())));
    engine.set_roster(Some(index));
    engine.set_sound_items(local.alerts.sound_items.clone());
    out.alert_profile
        .store(Arc::new(Some(local.alerts.clone())));
    engine.set_chat_filters(local.chat_filters.clone());
    out.chat_filters
        .store(Arc::new(Some(local.chat_filters.clone())));
}

/// Réécrit `local-settings.json` — best-effort : un échec est journalisé, le réglage reste
/// appliqué pour la session.
fn save_local_settings(local: &LocalSettings, path: &std::path::Path) {
    if let Err(err) = local.save_to(path) {
        tracing::warn!(%err, "réglages locaux non enregistrés (perdus au redémarrage)");
    }
}

pub fn spawn_engine_thread(
    log_path: PathBuf,
    handles: EngineHandles,
    proxy: EventLoopProxy<UserEvent>,
    settings_rx: mpsc::Receiver<EngineCommand>,
) {
    let EngineHandles {
        startup,
        snapshot,
        watchlist,
        watchlist_toast,
        completions,
        watchlist_definitions,
        watchlist_group,
        watchlist_initial,
        alert_profile: alert_profile_out,
        catalog,
        dungeons,
        chat_filters: chat_filters_out,
        roster: roster_out,
        roster_draft: roster_draft_out,
        history: history_tx,
        quests: quests_tx,
        await_account_settings,
    } = handles;
    thread::Builder::new()
        .name("overlay-engine".into())
        .spawn(move || {
            let mut engine = match Engine::new() {
                Ok(engine) => engine,
                Err(err) => {
                    tracing::error!("[erreur fatale] création de l'Engine QuickJS : {err}");
                    return;
                }
            };
            engine.set_watchlist_group(watchlist_group);
            if let Some(definitions) = watchlist_initial {
                engine.set_watchlist_entries(definitions);
            }
            // Dernier catalogue/référentiel de donjons déjà transmis à l'Engine (voir
            // `Engine::set_catalog`/`set_dungeons`) — comparés par pointeur à chaque tick pour ne
            // relayer qu'un VRAI changement. Pour le catalogue, protège
            // `hostIsKnownMonsterName` (voir `quickjs_engine.rs`) contre un vrai monstre qui se
            // révèle (mimique, brèche) confondu à tort avec une invocation.
            let mut last_seen_catalog: Option<Arc<CatalogIndex>> = None;
            let mut last_seen_dungeons: Option<Arc<DungeonIndex>> = None;
            // `mut` depuis `EngineCommand::ChangeLogPath` (2026-09-08, voir sa doc) : un nouveau
            // chemin respawne un tailer flambant neuf sur CE `rx`, remplaçant l'ancien récepteur —
            // l'ancien thread watcher se termine de lui-même dès que son émetteur est abandonné ici.
            //
            // Le chemin suit `rx` (`mut` pour la même raison) : le chien de garde d'ingestion a
            // besoin de connaître le fichier RÉELLEMENT suivi pour en lire la taille, pas celui du
            // démarrage — voir `IngestWatchdog`.
            let mut current_log_path = log_path;
            let mut rx = overlay_ingest::watcher::spawn(&current_log_path);
            // Voir `EngineHandles::startup` — posé une seule fois, jamais remis à `false` (un
            // changement de fichier en cours de session n'est pas un démarrage).
            let mut log_replayed = false;
            // Chien de garde d'ingestion (2026-09-17, voir `IngestWatchdog`) — le panneau Combat
            // figé en plein combat se rattrape tout seul.
            let mut watchdog = IngestWatchdog::new(
                std::time::Instant::now(),
                log_len(&current_log_path).unwrap_or(0),
            );
            // `true` quand une resynchronisation est due : posée par `EngineCommand::ResyncLog`
            // (geste de l'utilisateur) ou par le chien de garde, consommée en UN seul endroit plus
            // bas — deux déclencheurs, un seul chemin.
            let mut resync_requested = false;
            // **Échéance de publication d'une relecture en cours** — `Some` entre le respawn du
            // tailer et la fin du rattrapage.
            //
            // Tant qu'elle est posée, les lots du rattrapage sont ingérés SANS publier de snapshot :
            // le panneau garde ce qu'il affichait, et bascule d'un bloc sur l'état reconstruit. Sans
            // cela, une relecture de plusieurs dizaines de lots (`MAX_BATCH_LINES` = 2000 lignes
            // chacun) ferait défiler à l'écran tout l'historique du fichier, combat par combat,
            // avant de retomber sur le combat en cours — spectacle inutile pour un geste dont
            // l'utilisateur attend exactement l'inverse : que son panneau se remette à jour.
            //
            // L'instant qu'elle porte est un garde-fou, pas la fin normale du rattrapage : celle-ci
            // est le premier silence du watcher (branche `Timeout`) ou le premier lot qui n'est plus
            // étiqueté rattrapage. L'échéance ne sert qu'à ne jamais rester muet si aucun des deux
            // ne survenait — un panneau figé est le symptôme qu'on répare, pas celui qu'on installe.
            let mut resync_in_flight: Option<ResyncInFlight> = None;
            // **Les réglages locaux** (roster, profil d'alertes, recherches de chat) — lus ici,
            // appliqués et publiés tout de suite, réécrits à chaque validation des Options. Le
            // fichier absent (première version locale) donne les défauts, jusqu'à la recopie du
            // compte (`EngineCommand::AccountSettings`).
            let local_settings_path = local_settings::default_path();
            let mut local = LocalSettings::load_from(&local_settings_path).unwrap_or_default();
            apply_local_settings(
                &mut engine,
                &local,
                &LocalSettingsOut {
                    roster: &roster_out,
                    roster_draft: &roster_draft_out,
                    alert_profile: &alert_profile_out,
                    chat_filters: &chat_filters_out,
                },
            );
            // Les réglages du toast (durée, fermeture manuelle) des alertes de ramassage. C'est
            // ici qu'ils vivent parce que c'est ici que `hide_at` se calcule, au moment où l'alerte
            // naît.
            let mut alert_profile = local.alerts.clone();
            // Même rôle pour la carte de chat — envoyés par l'hôte dès le démarrage
            // (`SetChatToast`, depuis la config locale).
            let mut chat_toast = ChatToastSettings::default();
            // Même rôle pour la carte du décompte à zéro — jusqu'au 2026-09-16, elle prenait la
            // durée d'`alert_profile` ci-dessus, c'est-à-dire celle des alertes de ramassage.
            let mut countdown_toast = CountdownToastSettings::default();
            // Les trois interrupteurs — tout actif tant que l'hôte n'a rien dit (voir
            // `FeatureToggles::default`), comme pour une installation neuve.
            let mut features = FeatureToggles::default();
            // Les deux sourdines — aucune tant que l'hôte n'a rien dit (`AlertMutes::default`),
            // c'est-à-dire tout sonne, comme pour une installation neuve.
            let mut mutes = AlertMutes::default();
            // **Aucune ligne n'est ingérée avant la recopie des réglages, si elle est attendue**
            // (2026-09-21, restreint le 2026-11-29 à `await_account_settings`).
            //
            // Constat sur le journal du 2026-09-21 : le rattrapage initial de wakfu.log tournait
            // SANS roster, les réglages du compte arrivant onze secondes plus tard. Les événements
            // d'historique qu'il produit en gardent la trace pour toujours : achats HDV sans
            // `gameServer` (déduit d'un personnage du roster reconnu), échange entre deux
            // personnages du MÊME roster compté deux fois, combats sans classe de roster.
            //
            // Le roster est local et connu dès le démarrage, sauf au premier lancement d'une
            // version locale sur un poste qui avait un compte lié : il est alors recopié du compte
            // (`background::spawn_legacy_session_thread`), et c'est pour ce seul cas que l'attente
            // reste — bornée à `ACCOUNT_SETTINGS_WAIT`, pour ne jamais laisser l'overlay muet. Les
            // lots sont retenus dans l'ordre exact du fichier (rattrapage puis direct,
            // `is_initial_load` conservé) et rejoués d'un trait au premier `AccountSettings`, par
            // le même chemin que le direct — le parser QuickJS voit la même séquence que s'il avait
            // tout lu au fil de l'eau. `log_replayed`, lui, garde son sens de « fichier lu par le
            // watcher » : c'est ce que l'écran de chargement attend (`StartupProgress`).
            //
            // Une relecture demandée avant ça (`ChangeLogPath`, chien de garde) vide ce qui est
            // retenu : le nouveau watcher relit le fichier depuis sa première ligne.
            let mut account_ready = !await_account_settings;
            let account_wait_deadline = std::time::Instant::now() + ACCOUNT_SETTINGS_WAIT;
            let mut deferred_batches: std::collections::VecDeque<overlay_ingest::LineBatch> =
                std::collections::VecDeque::new();
            // Lots à traiter AVANT de relire le canal du watcher — remplis d'un coup par le premier
            // `AccountSettings` (voir `deferred_batches`), vidés un par un par la boucle ci-dessous.
            let mut ready_batches: std::collections::VecDeque<overlay_ingest::LineBatch> =
                std::collections::VecDeque::new();
            loop {
                // Non bloquant : n'attend jamais activement la recopie, seulement les lignes de
                // log (voir recv_timeout plus bas) — le rattrapage est LU sans attendre (voir
                // `deferred_batches`), seule son ingestion attend la recopie.
                let mut release_deferred = false;
                while let Ok(command) = settings_rx.try_recv() {
                    match command {
                        EngineCommand::AccountSettings(import) => {
                            let out = LocalSettingsOut {
                                roster: &roster_out,
                                roster_draft: &roster_draft_out,
                                alert_profile: &alert_profile_out,
                                chat_filters: &chat_filters_out,
                            };
                            match import {
                                AccountSettingsImport::Imported {
                                    settings,
                                    watchlist: account_watchlist,
                                } => {
                                    tracing::info!(
                                        sound_item_count = settings.alerts.sound_items.len(),
                                        chat_filter_count = settings.chat_filters.len(),
                                        watchlist_count = account_watchlist.len(),
                                        "[compte] réglages du compte recopiés en local"
                                    );
                                    local = settings;
                                    apply_local_settings(&mut engine, &local, &out);
                                    alert_profile = local.alerts.clone();
                                    if !account_watchlist.is_empty() {
                                        engine.set_watchlist_entries(account_watchlist);
                                    }
                                    save_local_settings(&local, &local_settings_path);
                                }
                                AccountSettingsImport::Unavailable => {
                                    tracing::info!(
                                        "[compte] réglages du compte indisponibles — réglages locaux par défaut enregistrés"
                                    );
                                    save_local_settings(&local, &local_settings_path);
                                }
                                AccountSettingsImport::AlreadyLocal
                                | AccountSettingsImport::Failed => {}
                            }
                            release_deferred = true;
                        }
                        EngineCommand::SetAlertProfile(profile) => {
                            tracing::info!(
                                sound_item_count = profile.sound_items.len(),
                                duration_seconds = profile.duration_seconds,
                                manual_close = profile.manual_close,
                                "[options] profil d'alerte appliqué depuis la fenêtre Options"
                            );
                            engine.set_sound_items(profile.sound_items.clone());
                            // Le brouillon validé devient la référence : rouvrir la fenêtre doit
                            // repartir de ce qu'on vient de régler.
                            alert_profile_out.store(Arc::new(Some(profile.clone())));
                            local.alerts = profile.clone();
                            save_local_settings(&local, &local_settings_path);
                            alert_profile = profile;
                        }
                        EngineCommand::SetChatFilters(filters) => {
                            tracing::info!(
                                filter_count = filters.len(),
                                "[options] recherches de chat appliquées depuis la fenêtre Options"
                            );
                            engine.set_chat_filters(filters.clone());
                            local.chat_filters = filters.clone();
                            save_local_settings(&local, &local_settings_path);
                            chat_filters_out.store(Arc::new(Some(filters)));
                        }
                        EngineCommand::SetRoster(roster) => {
                            let account_count = roster.accounts.len();
                            let character_count: usize =
                                roster.accounts.iter().map(|a| a.characters.len()).sum();
                            tracing::info!(
                                account_count,
                                character_count,
                                "[options] roster appliqué depuis la fenêtre Options"
                            );
                            // L'index de lecture se REFAIT depuis le roster édité : les deux
                            // publications viennent de la même valeur, elles ne peuvent pas
                            // diverger (voir `SharedRosterDraft`).
                            local.roster = roster;
                            save_local_settings(&local, &local_settings_path);
                            let index = local.roster_index();
                            roster_out.store(Arc::new(Some(index.clone())));
                            engine.set_roster(Some(index));
                            roster_draft_out.store(Arc::new(Some(local.roster.clone())));
                        }
                        EngineCommand::SetFeatures(toggles) => {
                            tracing::info!(
                                suivi = toggles.suivi,
                                alertes = toggles.alerts,
                                recherche = toggles.chat,
                                "[options] fonctionnalités actives"
                            );
                            features = toggles;
                        }
                        EngineCommand::SetAlertMutes(coupures) => {
                            tracing::info!(
                                suivi = coupures.suivi,
                                chat = coupures.chat,
                                "[options] sons d'alerte coupés"
                            );
                            mutes = coupures;
                        }
                        EngineCommand::SetChatToast(settings) => {
                            tracing::info!(
                                duration_seconds = settings.duration_seconds,
                                manual_close = settings.manual_close,
                                "[options] réglages de la carte de chat appliqués"
                            );
                            chat_toast = settings;
                        }
                        EngineCommand::SetTrackHdvRetrievals(track) => {
                            tracing::info!(
                                track,
                                "[options] suivi des objets récupérés de l'HDV appliqué"
                            );
                            engine.set_track_hdv_retrievals(track);
                        }
                        EngineCommand::SetCountdownToast(settings) => {
                            tracing::info!(
                                duration_seconds = settings.duration_seconds,
                                manual_close = settings.manual_close,
                                "[options] réglages de la carte de décompte appliqués"
                            );
                            countdown_toast = settings;
                        }
                        EngineCommand::SetWatchlistDefinitions {
                            definitions,
                            retirees,
                        } => {
                            tracing::info!(
                                entry_count = definitions.len(),
                                removed_count = retirees.len(),
                                "[options] liste de suivi appliquée depuis la fenêtre Options"
                            );
                            // Les compteurs vivants sont gardés par le moteur, jamais repris du
                            // brouillon — sauf ceux des entrées retirées pendant l'édition, voir
                            // la doc de la commande.
                            engine.set_watchlist_definitions(definitions, &retirees);
                        }
                        EngineCommand::SwitchWatchlistGroup { group, definitions } => {
                            tracing::info!(
                                group = %group,
                                entry_count = definitions.len(),
                                "[suivi] changement de groupe d'éléments suivis"
                            );
                            engine.switch_watchlist_group(group, definitions);
                        }
                        EngineCommand::RedefineWatchlistGroup {
                            group,
                            before,
                            after,
                            retirees,
                        } => {
                            tracing::info!(
                                group = %group,
                                entry_count = after.len(),
                                "[suivi] groupe inactif redéfini"
                            );
                            engine.redefine_watchlist_group(&group, &before, &after, &retirees);
                        }
                        EngineCommand::ForgetWatchlistGroup(group) => {
                            tracing::info!(group = %group, "[suivi] groupe supprimé, compteurs oubliés");
                            engine.forget_watchlist_group(&group);
                        }
                        EngineCommand::SetWatchlistCounter { name, kind, count } => {
                            if engine.set_watchlist_counter(&name, kind, count) {
                                tracing::info!(name = %name, ?kind, count, "[suivi] compteur modifié à la main");
                            } else {
                                tracing::warn!(
                                    name = %name,
                                    ?kind,
                                    "[suivi] compteur à modifier introuvable, rien fait"
                                );
                            }
                        }
                        EngineCommand::ChangeLogPath(new_path) => {
                            tracing::info!(
                                "[options] nouveau fichier de log : {} (ancien thread watcher \
                                 abandonné, session oubliée, rattrapage complet du nouveau fichier)",
                                new_path.display()
                            );
                            // Le nouveau fichier est relu depuis sa première ligne : la session
                            // repart de zéro AVANT, sinon chaque combat qu'il contient s'ajouterait
                            // à ce que l'ancien fichier avait déjà construit — et s'il s'agit du
                            // même fichier sous un autre chemin, se dupliquerait ligne à ligne
                            // (voir `Engine::forget_session`).
                            engine.forget_session();
                            snapshot.store(Arc::new(engine.snapshot()));
                            // Ce qui était retenu ou en cours de rejeu venait de l'ANCIEN fichier
                            // (voir `deferred_batches`) : le nouveau est relu depuis sa première
                            // ligne, rien de l'ancien ne doit s'y ajouter.
                            deferred_batches.clear();
                            ready_batches.clear();
                            rx = overlay_ingest::watcher::spawn(&new_path);
                            // Le chien de garde doit suivre le NOUVEAU fichier, et repartir sur un
                            // compteur neuf : le rattrapage qui commence est un progrès, pas un
                            // silence.
                            current_log_path = new_path;
                            watchdog.note_resync(
                                std::time::Instant::now(),
                                log_len(&current_log_path).unwrap_or(0),
                            );
                            // Publication NON suspendue, contrairement à `ResyncLog` : le panneau
                            // vient d'être vidé exprès (`snapshot.store` ci-dessus), il n'y a plus
                            // d'état à préserver le temps de la relecture — et l'utilisateur qui
                            // change de fichier s'attend précisément à voir l'ancien disparaître.
                            resync_in_flight = None;
                        }
                        EngineCommand::GameClosed => {
                            let removed = engine.prune_stale_fights();
                            if removed > 0 {
                                tracing::info!(
                                    removed,
                                    "[fenêtre de jeu] plus aucun client — combats en cours abandonnés purgés du disque"
                                );
                            }
                        }
                        EngineCommand::ResyncLog => {
                            tracing::info!(
                                "[rafraîchissement] resynchronisation de {} demandée",
                                current_log_path.display()
                            );
                            resync_requested = true;
                        }
                    }
                    watchlist.store(Arc::new(engine.watchlist_entries().to_vec()));
                    if let Some((group, entries)) = engine.drain_watchlist_definitions() {
                        let _ = watchlist_definitions.send(WatchlistDefinitions { group, entries });
                    }
                    let _ = proxy.send_event(UserEvent::NewSnapshot);
                }
                if !account_ready
                    && (release_deferred || std::time::Instant::now() >= account_wait_deadline)
                {
                    account_ready = true;
                    let batch_count = deferred_batches.len();
                    let line_count: usize = deferred_batches.iter().map(|b| b.lines.len()).sum();
                    if release_deferred {
                        tracing::info!(
                            batch_count,
                            line_count,
                            "réglages du compte reçus — rejeu des lots de wakfu.log retenus depuis le démarrage"
                        );
                    } else {
                        tracing::warn!(
                            batch_count,
                            line_count,
                            "réglages du compte toujours attendus — ingestion sans eux"
                        );
                    }
                    ready_batches.append(&mut deferred_batches);
                }
                let current_catalog = catalog.load_full();
                let already_seen = last_seen_catalog
                    .as_ref()
                    .is_some_and(|seen| Arc::ptr_eq(seen, &current_catalog));
                if !already_seen {
                    engine.set_catalog(Arc::clone(&current_catalog));
                    last_seen_catalog = Some(current_catalog);
                }
                let current_dungeons = dungeons.load_full();
                let dungeons_already_seen = last_seen_dungeons
                    .as_ref()
                    .is_some_and(|seen| Arc::ptr_eq(seen, &current_dungeons));
                if !dungeons_already_seen {
                    engine.set_dungeons(Arc::clone(&current_dungeons));
                    last_seen_dungeons = Some(current_dungeons);
                }
                // **Le chien de garde, puis la resynchronisation** — un seul endroit la fait, quel
                // que soit ce qui l'a demandée (geste de l'utilisateur ou blocage détecté).
                let now = std::time::Instant::now();
                if !resync_requested && watchdog.is_stalled(now, || log_len(&current_log_path)) {
                    tracing::warn!(
                        "[rafraîchissement] plus rien d'ingéré depuis {} s alors que {} continue de \
                         grossir — resynchronisation automatique",
                        STALL_TIMEOUT.as_secs(),
                        current_log_path.display()
                    );
                    resync_requested = true;
                }
                if resync_requested {
                    resync_requested = false;
                    // Même mécanique que `ChangeLogPath` sur le même fichier (voir sa doc) : la
                    // session est oubliée AVANT la relecture, sinon chaque combat du fichier
                    // s'ajouterait à ce qui a déjà été construit à partir des mêmes lignes.
                    // `forget_session` remet aussi `state_initialized` à `false`, ce qui redonne au
                    // premier lot du rattrapage le droit de repartir d'un état vide — c'est
                    // exactement ce qu'on veut ici, et l'inverse de ce qu'une rotation doit faire
                    // (§5.3 du plan).
                    engine.forget_session();
                    // Même règle que `ChangeLogPath` : la relecture repart de la première ligne,
                    // les lots retenus ou en cours de rejeu (voir `deferred_batches`) sont caducs.
                    deferred_batches.clear();
                    ready_batches.clear();
                    rx = overlay_ingest::watcher::spawn(&current_log_path);
                    watchdog.note_resync(now, log_len(&current_log_path).unwrap_or(0));
                    resync_in_flight = Some(ResyncInFlight {
                        deadline: now + RESYNC_PUBLISH_DEADLINE,
                        saw_batch: false,
                    });
                }
                // Un lot différé (voir `deferred_batches`) passe avant toute nouvelle lecture :
                // ils sont rejoués dans l'ordre exact du fichier, sans jamais s'intercaler avec
                // un lot du direct arrivé entre-temps.
                let batch = match ready_batches.pop_front() {
                    Some(batch) => batch,
                    None => match rx.recv_timeout(std::time::Duration::from_millis(200)) {
                        Ok(Ok(batch)) => batch,
                        Ok(Err(err)) => {
                            tracing::warn!(%err, "erreur de lecture de wakfu.log");
                            continue;
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            if !log_replayed {
                                log_replayed = true;
                                tracing::info!("rattrapage initial de wakfu.log terminé");
                                startup.mark_log_replayed();
                                let _ = proxy.send_event(UserEvent::StartupProgress);
                            }
                            // **Fin normale d'une relecture** : le watcher pousse les lots du
                            // rattrapage d'un trait (voir `overlay_ingest::watcher::run`), son premier
                            // silence en marque donc la fin — c'est déjà la règle qu'applique
                            // `log_replayed` juste au-dessus. L'état reconstruit bascule ici d'un seul
                            // coup, y compris quand le fichier était vide ou absent (aucun lot n'est
                            // alors jamais arrivé, et le panneau doit tout de même refléter cette
                            // session vide plutôt que de garder indéfiniment l'ancienne).
                            let resync_done = resync_in_flight
                                .as_ref()
                                .is_some_and(|state| state.saw_batch || now >= state.deadline);
                            if resync_done {
                                resync_in_flight = None;
                                snapshot.store(Arc::new(engine.snapshot()));
                                let _ = proxy.send_event(UserEvent::NewSnapshot);
                                tracing::info!("[rafraîchissement] panneau de combat resynchronisé");
                            }
                            // Une réussite de quête restée sans `End fight` : hors combat.
                            engine.flush_quest_carry();
                            let sync_events = engine.drain_sync_events();
                            if !sync_events.is_empty() {
                                let _ = history_tx.send(sync_events);
                            }
                            for burst in engine.drain_quest_bursts() {
                                let _ = quests_tx.send(burst);
                            }
                            continue;
                        }
                        Err(RecvTimeoutError::Disconnected) => break, // watcher arrêté (process en fin de vie)
                    },
                };
                // **Rien n'est ingéré avant la recopie attendue** (2026-09-21) — voir
                // `deferred_batches` : le lot est retenu tel quel, dans l'ordre, et rejoué dès
                // le premier `AccountSettings`. Le tailer, lui, a bien livré : ce n'est
                // pas la panne que guette le chien de garde, qui reprend son jugement au rejeu.
                if !account_ready {
                    watchdog.note_applied(
                        std::time::Instant::now(),
                        log_len(&current_log_path).unwrap_or(0),
                    );
                    deferred_batches.push_back(batch);
                    continue;
                }
                if !batch.is_initial_load && !log_replayed {
                    log_replayed = true;
                    startup.mark_log_replayed();
                    let _ = proxy.send_event(UserEvent::StartupProgress);
                }
                if let Err(err) = engine.ingest_batch(&batch) {
                    tracing::warn!(%err, "échec d'ingestion d'un lot, ligne(s) ignorée(s)");
                    // Volontairement PAS de `watchdog.note_applied` : un lot rejeté n'est
                    // pas un progrès, c'est précisément l'une des deux pannes que le chien
                    // de garde doit voir (voir sa doc).
                    continue;
                }
                let now = std::time::Instant::now();
                watchdog.note_applied(now, log_len(&current_log_path).unwrap_or(0));
                // Relecture en cours : on ingère sans publier tant que les lots sont ceux
                // du rattrapage — voir `resync_in_flight`. Le premier lot du direct (ou
                // l'échéance de sûreté) rend la main au flux normal.
                let publish = match resync_in_flight.as_mut() {
                    Some(state) => {
                        state.saw_batch = true;
                        // Le premier lot du direct (ou l'échéance de sûreté) rend la main
                        // au flux normal ; les lots du rattrapage, eux, restent muets.
                        !(batch.is_initial_load && now < state.deadline)
                    }
                    None => true,
                };
                if publish {
                    resync_in_flight = None;
                    snapshot.store(Arc::new(engine.snapshot()));
                }
                watchlist.store(Arc::new(engine.watchlist_entries().to_vec()));
                // Relayé tel quel au thread Historique (`history.sqlite3`) — ne bloque jamais ce
                // thread : l'écriture SQLite vit ailleurs.
                let sync_events = engine.drain_sync_events();
                if !sync_events.is_empty() {
                    let _ = history_tx.send(sync_events);
                }
                for burst in engine.drain_quest_bursts() {
                    let _ = quests_tx.send(burst);
                }
                // **Toujours drainé, même Suivi coupé** : laisser les alertes
                // s'accumuler dans le moteur les ferait toutes sortir d'un coup à la
                // réactivation, des heures après le ramassage qui les a produites. Voir
                // `EngineCommand::SetFeatures` — l'interrupteur met en sourdine, il ne met
                // pas en file d'attente.
                for alert in engine.drain_watchlist_alerts() {
                    // **La complétion part AVANT le garde de fonctionnalité**, et c'est la
                    // seule chose de cette boucle qui le fasse : décision utilisateur du
                    // 2026-09-17, le retrait est une conséquence du SEUIL, pas de
                    // l'animation ni de l'affichage. Suivi coupé, personne ne verra ni la
                    // carte ni la célébration — l'entrée aboutie n'en a pas moins fini son
                    // travail, et l'hôte doit pouvoir la retirer. Voir
                    // `WatchlistCompleted`.
                    let _ = completions.send(WatchlistCompleted {
                        key: panels::suivi_tab::key_of(&alert.name, alert.catalog_id),
                        name: alert.name.clone(),
                    });
                    if !features.suivi {
                        continue;
                    }
                    tracing::info!(
                        name = %alert.name,
                        reason = ?alert.reason,
                        "alerte de suivi (décompte à 0 ou objectif atteint)"
                    );
                    // **La carte s'affiche quoi qu'il arrive** : la sourdine ne coupe que
                    // le son (voir `EngineCommand::SetAlertMutes`).
                    if !mutes.suivi {
                        alert_sound::play_countdown_alert();
                    }
                    let created_at = std::time::Instant::now();
                    watchlist_toast.store(Arc::new(Some(WatchlistToast {
                        name: alert.name,
                        kind: alert.kind,
                        reason: match alert.reason {
                            WatchlistAlertReason::Countdown => {
                                WatchlistToastReason::Countdown
                            }
                            WatchlistAlertReason::Goal => WatchlistToastReason::Goal,
                        },
                        catalog_id: alert.catalog_id,
                        created_at,
                        confetti: panels::watchlist::build_confetti(),
                        hide_at: local_toast_deadline(created_at, &countdown_toast),
                    })));
                }
                // Ramassage d'un objet à son activé — INDÉPENDANT de la
                // watchlist ci-dessus, même mécanisme de toast (un seul emplacement
                // affiché à la fois : le plus récent des deux écrase l'autre, jamais de
                // file d'attente — acceptable, ces alertes sont rares et ≤ 5 s chacune).
                for alert in engine.drain_loot_alerts() {
                    // Même règle que ci-dessus : drainé quoi qu'il arrive, silencieux
                    // quand la fonctionnalité est coupée.
                    if !features.alerts {
                        continue;
                    }
                    tracing::info!(
                        name = %alert.name,
                        quantity = alert.quantity,
                        sound = alert.sound_enabled,
                        "alerte de ramassage"
                    );
                    // **La carte s'affiche quoi qu'il arrive**, comme pour le Suivi et
                    // le Chat ci-dessus/ci-dessous : un objet en mode silencieux
                    // (`panels::alerts_tab`) ne coupe que le son — voir
                    // `overlay_engine::LootAlert::sound_enabled`.
                    if alert.sound_enabled {
                        alert_sound::play_loot_alert();
                    }
                    let created_at = std::time::Instant::now();
                    watchlist_toast.store(Arc::new(Some(WatchlistToast {
                        name: alert.name,
                        kind: WatchlistKind::Item,
                        reason: WatchlistToastReason::Loot {
                            quantity: alert.quantity,
                        },
                        catalog_id: alert.catalog_id,
                        created_at,
                        confetti: panels::watchlist::build_confetti(),
                        hide_at: toast_deadline(created_at, &alert_profile),
                    })));
                }
                // Message de chat correspondant à une recherche (onglet « Chat »)
                // — INDÉPENDANT des deux alertes ci-dessus, même emplacement de toast.
                // **Un seul son par lot** (règle du web, `ChatPanelComponent`) et la
                // carte du DERNIER message trouvé : un lot en rafale ne doit pas
                // empiler cinq sons.
                // Drainé même recherche coupée (voir les deux blocs ci-dessus), puis
                // jeté : c'est `features.chat` qui décide si le lot fait du bruit.
                let chat_alerts = engine.drain_chat_alerts();
                let chat_alerts = if features.chat {
                    chat_alerts
                } else {
                    Vec::new()
                };
                for alert in &chat_alerts {
                    // **Sans l'auteur** (constat C6 de `docs/analyse-rgpd.md`) : c'est le
                    // pseudonyme d'un TIERS, qui n'a rien demandé, recopié dans un fichier
                    // conservé 14 jours. Le mot-clé et le canal disent tout ce qu'on vient
                    // lire ici — l'alerte est-elle partie, sur quelle recherche, sur quel
                    // canal ; qui l'a écrite se lit dans la carte à l'écran, pas au
                    // journal. Le nom reste disponible en `debug` (« Journal détaillé »)
                    // pour un diagnostic de correspondance.
                    tracing::info!(
                        word = %alert.filter.text,
                        channel = overlay_engine::channel_label(alert.channel),
                        "alerte de chat (recherche trouvée)"
                    );
                    tracing::debug!(
                        author = %alert.author,
                        word = %alert.filter.text,
                        "alerte de chat : auteur"
                    );
                }
                if let Some(alert) = chat_alerts.into_iter().last() {
                    // Même règle que pour le décompte : muette, l'alerte garde sa carte.
                    if !mutes.chat {
                        alert_sound::play_chat_alert();
                    }
                    let created_at = std::time::Instant::now();
                    watchlist_toast.store(Arc::new(Some(WatchlistToast {
                        name: alert.author.clone(),
                        kind: WatchlistKind::Item,
                        reason: WatchlistToastReason::Chat {
                            channel: alert.channel,
                            word: alert.filter.text,
                            author: alert.author,
                            message: alert.message,
                        },
                        catalog_id: None,
                        created_at,
                        // Pas de confettis : ce n'est pas une célébration.
                        confetti: Vec::new(),
                        hide_at: local_toast_deadline(created_at, &chat_toast),
                    })));
                }
                // Le réveil de l'UI suit la publication : rien de neuf à montrer pendant
                // une relecture suspendue, et une frame de plus par lot ferait clignoter
                // les fenêtres pour un snapshot qu'elles reliraient identique.
                if publish {
                    let _ = proxy.send_event(UserEvent::NewSnapshot);
                }
            }
        })
        .expect("échec de création du thread Engine");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Le cas nominal : le flux vit, rien ne doit être resynchronisé — même si le fichier grossit
    /// entre deux lots, ce qui est précisément ce qu'il fait tout le temps.
    #[test]
    fn flux_vivant_jamais_bloque() {
        let t0 = Instant::now();
        let mut watchdog = IngestWatchdog::new(t0, 0);
        watchdog.note_applied(t0, 1_000);
        assert!(!watchdog.is_stalled(t0 + Duration::from_secs(1), || Some(9_999)));
    }

    /// Au démarrage, un `wakfu.log` déjà volumineux dont rien ne sort encore n'est pas une panne —
    /// voir [`IngestWatchdog::new`] : c'est toute la raison d'amorcer `known_len` sur la taille du
    /// fichier plutôt que sur zéro.
    #[test]
    fn un_fichier_deja_plein_au_demarrage_n_est_pas_un_blocage() {
        let t0 = Instant::now();
        let watchdog = IngestWatchdog::new(t0, 4_000_000);
        assert!(!watchdog.is_stalled(t0 + Duration::from_secs(600), || Some(4_000_000)));
    }

    /// Le symptôme décrit par l'utilisateur : le jeu écrit (la taille monte), plus rien n'est
    /// digéré. C'est ce que le chien de garde existe pour voir.
    #[test]
    fn fichier_qui_grossit_sans_ingestion_declenche() {
        let t0 = Instant::now();
        let mut watchdog = IngestWatchdog::new(t0, 0);
        watchdog.note_applied(t0, 1_000);
        assert!(watchdog.is_stalled(t0 + STALL_TIMEOUT, || Some(1_400)));
    }

    /// Le silence seul ne suffit JAMAIS : hors combat, client fermé, joueur à l'arrêt, le log ne
    /// bouge pas pendant des minutes et il n'y a rien à rattraper.
    #[test]
    fn silence_sans_ecriture_ne_declenche_rien() {
        let t0 = Instant::now();
        let mut watchdog = IngestWatchdog::new(t0, 0);
        watchdog.note_applied(t0, 1_000);
        assert!(!watchdog.is_stalled(t0 + Duration::from_secs(600), || Some(1_000)));
    }

    /// Le délai compte autant que l'écriture : un lot en cours d'ingestion, une ligne encore
    /// incomplète en fin de fichier, le repli périodique du watcher — tout cela vit sous
    /// [`STALL_TIMEOUT`], et n'est pas une panne.
    #[test]
    fn avant_le_delai_rien_ne_declenche() {
        let t0 = Instant::now();
        let mut watchdog = IngestWatchdog::new(t0, 0);
        watchdog.note_applied(t0, 1_000);
        assert!(
            !watchdog.is_stalled(t0 + STALL_TIMEOUT - Duration::from_millis(1), || {
                Some(1_400)
            })
        );
    }

    /// Une rotation fait RETOMBER la taille : c'est tout autant un fichier à relire qu'un fichier
    /// qui grossit — d'où la comparaison d'inégalité, jamais de croissance.
    #[test]
    fn troncature_declenche_aussi() {
        let t0 = Instant::now();
        let mut watchdog = IngestWatchdog::new(t0, 0);
        watchdog.note_applied(t0, 1_000);
        assert!(watchdog.is_stalled(t0 + STALL_TIMEOUT, || Some(12)));
    }

    /// Fichier introuvable ou illisible : l'absence n'est pas une erreur (§5.1 du plan), et relire
    /// ce qui n'existe pas ne répare rien.
    #[test]
    fn fichier_absent_ne_declenche_rien() {
        let t0 = Instant::now();
        let mut watchdog = IngestWatchdog::new(t0, 0);
        watchdog.note_applied(t0, 1_000);
        assert!(!watchdog.is_stalled(t0 + Duration::from_secs(600), || None));
    }

    /// Une panne qui résiste ne doit pas relancer une relecture complète toutes les huit secondes :
    /// la période de grâce borne la cadence, puis laisse le chien de garde réessayer.
    #[test]
    fn periode_de_grace_borne_la_cadence() {
        let t0 = Instant::now();
        let mut watchdog = IngestWatchdog::new(t0, 0);
        watchdog.note_resync(t0, 1_000);
        assert!(!watchdog.is_stalled(t0 + STALL_TIMEOUT, || Some(5_000)));
        assert!(
            !watchdog.is_stalled(t0 + RESYNC_COOLDOWN - Duration::from_millis(1), || {
                Some(5_000)
            })
        );
        assert!(watchdog.is_stalled(t0 + RESYNC_COOLDOWN, || Some(5_000)));
    }

    /// La période de grâce est ABSOLUE : elle court jusqu'au bout même si des lots s'appliquent
    /// entre-temps. C'est ce qui borne le coût dans le pire cas — une panne qui revient aussitôt
    /// après chaque relecture (parser durablement en échec, par exemple) ferait sinon repasser le
    /// fichier entier dans QuickJS toutes les huit secondes. Le prix payé est une panne SUIVANTE
    /// vue au bout de trente secondes plutôt que de huit, sans conséquence pour un garde-fou qui
    /// ne se déclenche qu'exceptionnellement.
    #[test]
    fn la_grace_court_meme_si_des_lots_passent() {
        let t0 = Instant::now();
        let mut watchdog = IngestWatchdog::new(t0, 0);
        watchdog.note_resync(t0, 1_000);
        watchdog.note_applied(t0 + Duration::from_secs(1), 5_000);
        assert!(!watchdog.is_stalled(t0 + Duration::from_secs(2), || Some(5_400)));
        assert!(
            !watchdog.is_stalled(t0 + Duration::from_secs(1) + STALL_TIMEOUT, || {
                Some(5_400)
            })
        );
        assert!(watchdog.is_stalled(t0 + RESYNC_COOLDOWN, || Some(5_400)));
    }
}
