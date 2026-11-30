//! Persistance de la configuration utilisateur de l'overlay — §5.1 du plan d'architecture : le
//! chemin de `wakfu.log` doit être « toujours surchargeable par la config et par un sélecteur de
//! fichier dans l'UI ». Un seul fichier TOML pour tous les réglages locaux (voir
//! [`OverlayConfig`]) plutôt qu'un fichier par réglage — il en porte deux depuis le 2026-09-13 :
//! le chemin de log et l'affichage permanent du panneau Combat.
//!
//! **Ce qui vit ici, et ce qui n'y vit pas** : la config locale porte ce qui dépend de la MACHINE
//! (un chemin de fichier) ou de la fenêtre de jeu qu'on a sous les yeux (l'encombrement de
//! l'overlay à l'écran). Le roster, le profil d'alertes et les recherches de chat vivent dans les
//! réglages locaux (`overlay_engine::local_settings`, `local-settings.json`) — sur le compte
//! jusqu'au 2026-11-29, recopiés une fois à la première connexion de cette version.
//!
//! **Une exception, assumée (2026-09-30) : les groupes d'éléments suivis**
//! ([`WatchlistGroupsConfig`]). Le compte ne connaissait qu'une liste suivie — celle du groupe
//! actif — et les groupes n'avaient nulle part ailleurs où vivre ; depuis le 2026-11-29, la liste
//! active vit ici aussi, seule source au démarrage. Leurs compteurs, eux, restent dans le fichier de compteurs du moteur
//! (`watchlist-counts.json`, rangés par groupe) : ils changent à chaque ramassage, ce fichier-ci
//! à la validation d'une fenêtre.
//!
//! **Priorité de résolution du chemin au démarrage** (voir `resolve_log_path`, partagé par
//! `main.rs` et `bin/wakfu-companion-overlay-x11.rs`) : argument CLI explicite > chemin sauvegardé
//! ici (choisi via la modale Options, `panels::options_modal`) > découverte automatique
//! (`overlay_ingest::discovery::discover`).
//!
//! Emplacement du fichier : `directories::ProjectDirs` (déjà une dépendance de ce crate, utilisée
//! par ailleurs pour le repli du jeton de compte natif — voir §7.2 du plan) —
//! `%APPDATA%\Oumbra\wakfu-companion-overlay\config\config.toml` sous Windows,
//! `$XDG_CONFIG_HOME/wakfu-companion-overlay/config.toml` (ou `~/.config/...`) sous Linux.
//! Chargement/sauvegarde **best-effort** : un échec (droits insuffisants, disque plein, fichier
//! corrompu) n'est jamais fatal, seulement journalisé — un utilisateur dans ce cas retombe
//! simplement sur la découverte automatique à chaque lancement, comme avant l'existence de ce
//! module.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use overlay_engine::{WatchlistEntry, WatchlistKind, WatchlistMode, DEFAULT_GROUP_ID};

use crate::shortcuts::ShortcutBindings;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayConfig {
    /// Chemin explicite de `wakfu.log`, choisi par l'utilisateur via la modale Options — voir
    /// doc de module pour l'ordre de priorité au démarrage et
    /// `engine_thread::EngineCommand::ChangeLogPath` pour le rechargement à chaud (sans
    /// redémarrer l'overlay) quand ce réglage change en cours de session.
    pub log_path: Option<PathBuf>,
    /// Le panneau Combat reste-t-il affiché **en dehors des combats** ?
    ///
    /// `false` par défaut (demande du 2026-09-13) : la fenêtre Combat n'apparaît qu'au début d'un
    /// combat et se referme quand il est terminé — le reste du temps, rien ne recouvre le jeu.
    /// `true` restaure le comportement d'origine, une fenêtre affichée en permanence (avec son
    /// « Aucun combat pour l'instant. », voir `panels::combat::show`) : c'est un choix
    /// d'encombrement à l'écran, laissé à l'utilisateur.
    ///
    /// `#[serde(default)]` : un `config.toml` écrit avant ce champ reste lisible, et retombe donc
    /// sur le nouveau défaut plutôt que de faire échouer tout le chargement (voir doc de module —
    /// un parsing en échec repart de `OverlayConfig::default()`, chemin de log compris).
    #[serde(default)]
    pub combat_always_visible: bool,
    /// Le panneau Combat est-il posé **à droite** de la fenêtre de jeu plutôt qu'à gauche ?
    ///
    /// `false` par défaut : l'overlay Combat est collé au bord GAUCHE du client depuis toujours
    /// (voir `main.rs::App::anchor_position`). `true` (demande utilisateur du 2026-09-17 —
    /// « permettre à l'utilisateur d'afficher l'overlay combat à droite plutôt qu'à gauche ») le
    /// colle au bord DROIT, et **retourne toute son interface en miroir vertical** pour qu'elle
    /// s'ouvre vers l'intérieur de l'écran plutôt que de lui tourner le dos — portraits, images de
    /// monstre, icônes et images de sort exceptées, qui restent à l'endroit (voir
    /// `crate::mirror`).
    ///
    /// Même nature que [`Self::combat_always_visible`] : un choix d'encombrement à l'écran, donc
    /// une config LOCALE (l'écran qu'on a devant soi, pas le joueur) et non un réglage de compte.
    /// `#[serde(default)]` pour la même raison qu'elle — une config écrite avant ce champ reste
    /// lisible et garde le panneau à gauche.
    #[serde(default)]
    pub combat_on_right: bool,
    /// **À quelle hauteur l'utilisateur a posé le panneau Combat** (2026-09-17) : ordonnée de son
    /// CONTENU, en pixels physiques depuis le bord haut de la fenêtre de jeu. `None` = jamais
    /// déplacé, donc le centrage vertical d'origine (`combat_placement::default_offset`) — ce qui
    /// n'est pas la même chose que « posé exactement au centre » : c'est ce que l'aimantation du
    /// glisser rétablit, et le glyphe de replacement de la rangée d'actions avec elle.
    ///
    /// **Une seule clé, pour les deux côtés** : « même s'il change de côté, la hauteur est
    /// conservée » (demande utilisateur). L'abscisse, elle, n'est jamais un réglage — elle vaut le
    /// bord gauche ou le bord droit du client selon [`Self::combat_on_right`], voir
    /// `combat_placement::window_position`.
    ///
    /// **Relative à la fenêtre de jeu, jamais à l'écran**, comme [`Self::recap_position_x`] et
    /// pour la même raison : le client se déplace, change de taille, passe d'un écran à l'autre.
    /// L'origine est `GameRect::top` — la fenêtre de jeu ENTIÈRE, sur laquelle ce panneau est
    /// centré depuis toujours, et non la zone cliente comme la bande Récap.
    ///
    /// **C'est le haut du CONTENU, pas celui de sa fenêtre OS** : celle-ci commence
    /// `render_content::COMBAT_TOP_MARGIN` px plus haut (la place de l'infobulle du switch
    /// Alliés/Ennemis, où vit aussi la rangée d'actions). Un fichier qu'on ouvre à la main dit
    /// ainsi où l'on voit le panneau, pas où commence une marge invisible.
    ///
    /// **Locale et non au compte**, comme ses voisines : une position à l'écran dépend de la
    /// fenêtre de jeu qu'on a sous les yeux, pas du joueur — et le serveur n'accepte que des clés
    /// connues (même raison que `chat_alert_duration_seconds`).
    #[serde(default)]
    pub combat_position_y: Option<i32>,
    /// **Le panneau Combat est-il verrouillé ?** (2026-09-17) — le cadenas de sa rangée d'actions
    /// (`panels::combat::CombatChrome::locked`). Verrouillé, sa poignée latérale disparaît : plus
    /// rien ne se saisit, et le curseur reste celui du système au-dessus d'elle.
    ///
    /// **Le défaut est `false`, DÉVERROUILLÉ** — demande explicite de l'utilisateur (« par défaut
    /// il sera unlock, et l'utilisateur pourra cliquer pour verrouiller la position »), et
    /// l'inverse du défaut de la bande Récap ([`Self::recap_locked`]) : ce qui se saisit ici n'est
    /// pas tout le fond du panneau mais une poignée dédiée, une lisière de quelques pixels sur son
    /// bord extérieur (`panels::combat::HANDLE_WIDTH`) — un clic malencontreux dans le panneau ne
    /// le déplace donc pas, et il n'y a rien à protéger par défaut.
    ///
    /// **Locale et non au compte**, comme la hauteur qu'elle protège.
    #[serde(default)]
    pub combat_locked: bool,
    /// **Le panneau Combat est-il réduit ?** (2026-09-28) — sa flèche de repli
    /// (`panels::combat::CombatChrome::collapsed`). Réduit, il ne garde que le switch de camp, le
    /// total de la grandeur affichée et le cadre des portraits. Déplié par défaut ; **locale**,
    /// comme le verrou et la hauteur du panneau.
    #[serde(default)]
    pub combat_collapsed: bool,
    /// Durée d'affichage de la carte d'alerte de **chat**, en secondes (onglet « Chat », voir
    /// `panels::chat_tab::ChatToastSettings`). **Ici et non au compte**, par exception au principe
    /// de la doc de module : ce réglage n'a pas d'équivalent web, et le serveur n'accepte que des
    /// clés connues — le jour où il en porte une, il y migre. `None` = défaut.
    #[serde(default)]
    pub chat_alert_duration_seconds: Option<f32>,
    /// La carte d'alerte de chat ne se ferme qu'à la main — même exception, même raison.
    #[serde(default)]
    pub chat_alert_manual_close: bool,
    /// Durée d'affichage de la carte de **décompte arrivé à zéro** du Suivi, en secondes — ligne
    /// « Fermeture automatique des notifications de décompte » de la section « Suivi » de l'onglet
    /// « Paramètres » (2026-09-16, voir `panels::suivi_tab::CountdownToastSettings`).
    ///
    /// **Ici et non au compte**, même exception et même raison que
    /// [`Self::chat_alert_duration_seconds`] : ce réglage n'a pas d'équivalent web, et le serveur
    /// n'accepte que des clés connues. `None` = défaut (5 s).
    ///
    /// Avant cette clé, la carte du décompte empruntait la durée du **profil d'alertes de
    /// ramassage** (`AlertProfile`, descendue du compte) : régler l'une réglait l'autre.
    #[serde(default)]
    pub countdown_alert_duration_seconds: Option<f32>,
    /// La carte de décompte ne se ferme qu'à la main — même exception, même raison.
    #[serde(default)]
    pub countdown_alert_manual_close: bool,
    /// **Retirer un suivi complété** — case « Supprimer les éléments suivis lorsqu'ils sont
    /// complétés » de la section « Suivi » de l'onglet « Paramètres » (2026-09-17, voir
    /// `panels::suivi_tab::CompletionSettings`).
    ///
    /// Un décompte arrivé à 0 et un objectif atteint ont fini leur travail : cochée — le défaut —
    /// l'entrée disparaît de la bande **et du compte** une fois la célébration jouée. Décochée,
    /// elle reste, compteur à sa cible.
    ///
    /// **Ici et non au compte**, même exception et même raison que
    /// [`Self::countdown_alert_duration_seconds`] : ce réglage n'a pas d'équivalent web, et le
    /// serveur n'accepte que des clés connues. Son EFFET, lui, part bien au compte — c'est la
    /// liste de suivi amputée qui monte par `PATCH /api/v1/settings`.
    ///
    /// `#[serde(default = "actif")]` et non le simple `#[serde(default)]` de ses voisines, qui
    /// vaudrait `false` : c'est le comportement demandé, il ne doit pas dépendre de l'ancienneté
    /// du fichier de configuration.
    #[serde(default = "actif")]
    pub suivi_remove_on_complete: bool,
    /// **Célébrer un suivi complété** — case « Activer l'animation de complétion » de la même
    /// section, sous la précédente mais **indépendante** d'elle (les quatre combinaisons ont un
    /// sens, voir `panels::suivi_tab::CompletionSettings`).
    ///
    /// Décochée, un suivi complété est retiré sans cérémonie — ou reste tel quel si le retrait
    /// l'est aussi. Même politique que sa voisine pour le reste.
    #[serde(default = "actif")]
    pub suivi_completion_animation: bool,
    /// Prévenir par une **notification du système** qu'un personnage du joueur doit jouer
    /// (section « Combat » de l'onglet Paramètres, 2026-09-14).
    ///
    /// `false` par défaut : une notification système est le seul réglage de l'overlay qui déborde
    /// de l'écran de jeu (barre de notifications, téléphone apparié sous Windows…), elle ne
    /// s'active donc que si on la demande.
    ///
    /// **Locale et non au compte**, comme ses voisines : elle dépend de la machine — un multicompte
    /// sur un seul écran n'a pas les mêmes besoins que deux écrans côte à côte, et c'est la même
    /// machine qui porte ou non un démon de notifications.
    ///
    /// `#[serde(default)]` : un `config.toml` écrit avant ce champ reste lisible, voir
    /// `combat_always_visible`.
    #[serde(default)]
    pub turn_notification: bool,
    /// La notification de tour s'affiche **sans son** — case « Couper le son des notifications »,
    /// sous `turn_notification` dont elle dépend (grisée tant que celle-ci est décochée, demande
    /// du 2026-09-14). Locale pour la même raison qu'elle : c'est la machine, et l'endroit où elle
    /// est, qui décident si un son est bienvenu. `#[serde(default)]` comme ses voisines.
    #[serde(default)]
    pub turn_notification_muted: bool,
    /// La fonctionnalité **Suivi** est-elle active ? — case « Activer le suivi », tout en haut de
    /// l'onglet du même nom (2026-09-15).
    ///
    /// Décochée, l'onglet entier est grisé et inerte (voir `panels::suivi_tab::show`), le bandeau
    /// in-game n'affiche plus aucune tuile suivie et l'alerte de décompte à zéro ne se déclenche
    /// plus (voir `engine_thread::FeatureToggles`). **Le moteur, lui, continue de compter** : rien
    /// n'est remis à zéro ni effacé du compte, et réactiver la case retrouve la liste et ses
    /// compteurs exactement où ils en étaient. Désactiver une fonctionnalité met son affichage en
    /// sourdine, ça ne détruit pas de données.
    ///
    /// **Locale et non au compte**, comme ses voisines : ce qu'on accepte de voir par-dessus son
    /// jeu dépend de l'écran qu'on a devant soi — un multicompte qui n'ouvre l'overlay que pour
    /// les combats sur une machine peut vouloir tout le Suivi sur l'autre. Le serveur, de plus,
    /// n'accepte que des clés connues (même raison que `chat_alert_duration_seconds`).
    ///
    /// **`true` par défaut, y compris pour une config écrite avant ce champ** : d'où
    /// `#[serde(default = "actif")]` et non le simple `#[serde(default)]` de ses voisines, qui
    /// vaudrait `false` et couperait le Suivi de tous ceux qui l'utilisent déjà au premier
    /// lancement de cette version.
    #[serde(default = "actif")]
    pub suivi_enabled: bool,
    /// La fonctionnalité **Alertes** est-elle active ? — case « Activer la surveillance du drop ». Décochée,
    /// l'onglet est grisé et inerte, et le ramassage d'un objet à son activé ne joue plus rien et
    /// n'affiche plus de carte. Même politique que [`Self::suivi_enabled`] pour le reste (liste
    /// conservée au compte, `true` par défaut).
    #[serde(default = "actif")]
    pub alerts_enabled: bool,
    /// La fonctionnalité **Recherche de chat** est-elle active ? — case « Activer la recherche ».
    /// Décochée, l'onglet « Chat » est grisé et inerte, et aucun message trouvé ne fait plus
    /// sonner l'overlay ni n'affiche de carte. Même politique que [`Self::suivi_enabled`].
    #[serde(default = "actif")]
    pub chat_enabled: bool,
    /// Le **détail des combats** est-il actif ? — case « Activer le détail des combats », en tête
    /// de la section « Combat » de l'onglet « Paramètres » (2026-09-15).
    ///
    /// Décochée, **aucune fenêtre Combat n'est montrée**, combat en cours compris (voir
    /// `panels::combat::should_show`) : c'est l'interrupteur de la fonctionnalité entière, pas un
    /// réglage d'encombrement comme [`Self::combat_always_visible`] — que cette case commande
    /// d'ailleurs, et grise, dans la fenêtre Options.
    ///
    /// **Le moteur continue de compter** : les combats sont toujours mesurés et synchronisés vers
    /// le compte, exactement comme pour les trois interrupteurs ci-dessus. Recocher la case
    /// retrouve le panneau en l'état, sans relire le log.
    ///
    /// **Locale et non au compte**, comme ses voisines, et `#[serde(default = "actif")]` pour la
    /// même raison qu'elles : une config écrite avant ce champ garde son panneau de combat.
    #[serde(default = "actif")]
    pub combat_enabled: bool,
    /// Le **suivi des sorts** est-il actif ? — case « Activer le suivi des sorts », sous la
    /// précédente **dont elle dépend** (grisée tant que le détail des combats est décoché, sans
    /// changer de valeur : on la retrouve telle quelle en le rallumant).
    ///
    /// Décochée, le panneau Combat garde ses portraits et ses barres et perd le bloc « ligne de
    /// sorts » (`panels::combat_spell_block`) ainsi que les marques qu'il pose sur les médaillons.
    /// Même politique que [`Self::combat_enabled`] pour le reste.
    #[serde(default = "actif")]
    pub spells_enabled: bool,
    /// La bande **Récap de session** est-elle active ? — case « Activer le récap de session », en
    /// tête de la section « Recap » de l'onglet « Paramètres » (2026-09-16).
    ///
    /// Décochée, la bande XP / Kamas / Combats / Challenges / Durée posée en haut à gauche de la
    /// fenêtre de jeu n'est plus montrée (voir `panels::recap`). Même politique que ses voisines
    /// pour le reste : le moteur continue de compter, rien n'est effacé, et
    /// `#[serde(default = "actif")]` garde la bande allumée pour une config écrite avant ce champ.
    #[serde(default = "actif")]
    pub recap_enabled: bool,
    /// La bande Récap affiche-t-elle la **durée de la session** ? — case « Afficher la durée de
    /// la session », sous l'interrupteur de la bande dont elle dépend (2026-09-16, tard). Voir
    /// `panels::recap::RecapCells` ; même politique que ses voisines, `actif` par défaut.
    #[serde(default = "actif")]
    pub recap_duration_enabled: bool,
    /// La bande Récap affiche-t-elle les **combats** (gagnés − perdus) ? — case « Afficher les
    /// combats », même famille que [`Self::recap_duration_enabled`].
    #[serde(default = "actif")]
    pub recap_fights_enabled: bool,
    /// La bande Récap affiche-t-elle les **challenges** (réussis − échoués) ? — case « Afficher
    /// les challenges », même famille que [`Self::recap_duration_enabled`].
    #[serde(default = "actif")]
    pub recap_challenges_enabled: bool,
    /// **Reprendre la session du Récap après une pause** — case « Reprendre la session après une
    /// pause de moins de … min » de la section « Recap » (2026-09-17, voir
    /// `crate::recap_session::ResumeSettings`). Décochée, chaque retour dans le jeu repart de
    /// zéro. Cochée pour une config écrite avant ce champ.
    ///
    /// **Ici et non au compte**, même exception et même raison que
    /// [`Self::countdown_alert_duration_seconds`] : pas d'équivalent web.
    #[serde(default = "actif")]
    pub recap_resume_enabled: bool,
    /// La tolérance de pause, en minutes — `None` = défaut
    /// (`crate::recap_session::DEFAULT_RESUME_MINUTES`, 60). Bornée à la lecture.
    #[serde(default)]
    pub recap_resume_minutes: Option<i64>,
    /// **Où l'utilisateur a posé la bande Récap** (2026-09-17) : abscisse du BLOC en pixels
    /// physiques depuis le bord gauche de la fenêtre de jeu. `None` = jamais déplacée, donc
    /// l'ancrage d'origine sous les boutons du client (`main.rs::GAME_RECAP_EDGE_MARGIN_PX` /
    /// `GAME_RECAP_TOP_MARGIN_PX`) — ce qui n'est pas la même chose que « posée exactement au
    /// défaut » : c'est ce que l'aimantation du glisser-déposer rétablit, et le bouton de retour
    /// de la bande elle-même (`panels::recap`) avec elle.
    ///
    /// **Relative à la fenêtre de jeu, jamais à l'écran** : le client se déplace, change de
    /// taille, passe d'un écran à l'autre ; seul un décalage depuis son coin garde la bande là
    /// où l'utilisateur l'a accrochée. L'origine est celle de l'ancrage
    /// (`GameRect::left`/`client_top`, donc la zone cliente — le client dessine sa fausse barre
    /// de titre dedans, voir `GameRect::client_top`).
    ///
    /// **C'est le coin du BLOC, pas celui de sa fenêtre OS** : celle-ci commence
    /// `render_content::RECAP_TOOLTIP_RESERVE` px plus haut (la place de ses infobulles). Un
    /// fichier qu'on ouvre à la main dit ainsi où l'on voit la bande, pas où commence une marge
    /// invisible.
    ///
    /// **Ici et non au compte**, comme ses voisines : une position à l'écran dépend de la
    /// fenêtre de jeu qu'on a sous les yeux, pas du joueur — et le serveur n'accepte que des
    /// clés connues (même raison que `chat_alert_duration_seconds`).
    ///
    /// Deux clés PLATES plutôt qu'une table `[recap_position]`, pour la même raison que les
    /// interrupteurs de fonctionnalité : un fichier qu'on ouvre à la main se lit mieux sans
    /// table intermédiaire, et une table ne pourrait pas se glisser avant `[shortcuts]` sans
    /// déplacer les clés de racine qui la suivent.
    #[serde(default)]
    pub recap_position_x: Option<i32>,
    /// Ordonnée du bloc Récap, même origine et même politique que [`Self::recap_position_x`] —
    /// les deux vont toujours ensemble (voir [`OverlayConfig::recap_position`], qui ne rend une
    /// position que si les deux sont là).
    #[serde(default)]
    pub recap_position_y: Option<i32>,
    /// **Où l'utilisateur a posé le bouton œil** (2026-09-28, demande utilisateur : « permets à
    /// l'utilisateur de placer ce bouton où il le souhaite ») — abscisse de son coin haut-gauche,
    /// en pixels physiques depuis le coin haut-gauche de la zone cliente du jeu. `None` : jamais
    /// déplacé, il suit son ancrage d'origine (`click_through_placement::DEFAULT_OFFSET`).
    ///
    /// Mêmes règles que [`Self::recap_position_x`] : relative au jeu, ici et non au compte, deux
    /// clés plates.
    #[serde(default)]
    pub click_through_position_x: Option<i32>,
    /// Ordonnée du bouton œil — voir [`Self::click_through_position_x`].
    #[serde(default)]
    pub click_through_position_y: Option<i32>,
    /// **Où l'utilisateur a posé le bandeau Suivi** (2026-09-28, demande utilisateur : « que
    /// l'utilisateur puisse déplacer le suivi comme il l'entend, n'importe où sur l'écran, et que
    /// ce soit enregistré comme le récap ») — abscisse du coin haut-gauche de sa fenêtre, en pixels
    /// physiques depuis le coin haut-gauche de la zone cliente du jeu. `None` : jamais déplacé, il
    /// reste centré en haut du jeu (`watchlist_placement`).
    ///
    /// Mêmes règles que [`Self::recap_position_x`] : relative au jeu, ici et non au compte, deux
    /// clés plates.
    #[serde(default)]
    pub watchlist_position_x: Option<i32>,
    /// Ordonnée du bandeau Suivi — voir [`Self::watchlist_position_x`].
    #[serde(default)]
    pub watchlist_position_y: Option<i32>,
    /// **Le bandeau Suivi est-il vertical ?** (2026-09-28) — l'icône d'orientation de sa
    /// poignée. Horizontal par défaut, comme il l'a toujours été ; vertical, les tuiles
    /// s'empilent sous le carré de contrôle, pour coller le bandeau à un bord latéral du jeu.
    #[serde(default)]
    pub watchlist_vertical: bool,
    /// **La bande Récap est-elle verrouillée ?** (2026-09-17) — le cadenas de sa rangée
    /// d'actions (`panels::recap::RecapChrome::locked`). Verrouillée, elle ne se saisit plus à la
    /// souris et le curseur redevient celui du système au-dessus d'elle.
    ///
    /// **Le défaut est `true`, verrouillée** : tout le fond de la bande est une poignée (elle n'a
    /// pas la place d'en porter une dédiée, voir `panels::recap`), donc non verrouillée, le
    /// moindre clic dessus en mode interactif la déplace. On la déverrouille pour la ranger, on
    /// la reverrouille ensuite — c'est le geste que les deux glyphes racontent. Une config écrite
    /// avant cette clé se verrouille donc au premier lancement, y compris pour une bande déjà
    /// déplacée : sa position, elle, ne bouge pas.
    ///
    /// **Locale et non au compte**, comme la position qu'elle protège : le serveur n'accepte que
    /// des clés connues (même raison que `chat_alert_duration_seconds`).
    #[serde(default = "actif")]
    pub recap_locked: bool,
    /// **Où l'utilisateur a posé le suivi des quêtes** (2026-11-30) — abscisse du coin
    /// haut-gauche du bloc, en pixels physiques depuis le coin haut-gauche de la zone cliente du
    /// jeu. `None` : jamais déplacé, il reste en haut à droite (`quest_placement`). Mêmes règles
    /// que [`Self::recap_position_x`].
    #[serde(default)]
    pub quest_position_x: Option<i32>,
    /// Ordonnée du suivi des quêtes — voir [`Self::quest_position_x`].
    #[serde(default)]
    pub quest_position_y: Option<i32>,
    /// Le suivi des quêtes est-il verrouillé ? Verrouillé par défaut, comme la bande Récap : tout
    /// son fond est une poignée.
    #[serde(default = "actif")]
    pub quest_locked: bool,
    /// Le suivi des quêtes est-il réduit à son en-tête ?
    #[serde(default)]
    pub quest_compact: bool,
    /// L'alerte de **décompte à zéro** du Suivi est-elle muette ? — case « Couper le son des
    /// notifications », sous la ligne « Tester le son de l'alerte » de l'onglet « Suivi »
    /// (2026-09-15, voir `panels::notifications`).
    ///
    /// Cochée, le décompte arrivé à zéro affiche toujours sa carte par-dessus le jeu : c'est le
    /// SON qui se tait, pas la fonctionnalité — celle-ci a sa propre clé ([`Self::suivi_enabled`]),
    /// qui coupe les deux canaux.
    ///
    /// **Locale et non au compte**, comme ses voisines : un son bienvenu au casque ne l'est pas
    /// forcément sur la machine du salon, et le serveur n'accepte que des clés connues (même
    /// raison que `chat_alert_duration_seconds`).
    ///
    /// `#[serde(default)]` — et non `default = "actif"` comme les trois drapeaux ci-dessus : le
    /// défaut d'une sourdine est d'être LEVÉE, c'est-à-dire `false`.
    #[serde(default)]
    pub suivi_alert_muted: bool,
    /// L'alerte de **message trouvé** du Chat est-elle muette ? — même case, dans l'onglet
    /// « Chat », et même politique que [`Self::suivi_alert_muted`] : la carte reste, le son part.
    #[serde(default)]
    pub chat_alert_muted: bool,
    /// **Volumes des quatre sons, en pour cent** — curseur et champ posés après le bouton d'essai
    /// de chaque section de « Paramètres » (2026-09-30, voir
    /// [`crate::alert_sound::AlertVolumes`]). Un par son : les fichiers n'ont pas le même niveau,
    /// et chacun n'est pas sensible de la même façon aux aigus et aux graves.
    ///
    /// **Locaux**, comme les sourdines : le bon volume dépend de la machine et du casque. Champs
    /// PLATS dans le TOML, même raison que les interrupteurs de fonctionnalité. Défaut **100** :
    /// un `config.toml` écrit avant ces clés joue ses sons au volume d'avant. Relus bornés à
    /// `1..=100` par [`Self::alert_volumes`], jamais tels qu'écrits à la main.
    #[serde(default = "volume_plein")]
    pub turn_notification_volume: u8,
    #[serde(default = "volume_plein")]
    pub suivi_alert_volume: u8,
    #[serde(default = "volume_plein")]
    pub loot_alert_volume: u8,
    #[serde(default = "volume_plein")]
    pub chat_alert_volume: u8,
    /// **Installer automatiquement les mises à jour au démarrage** — case de la section « Mise à
    /// jour » de l'onglet « Paramètres » (2026-09-15, `docs/plan-mise-a-jour.md` §8.2, décision 3
    /// du mainteneur : oui par défaut). Cochée, une version plus récente trouvée derrière l'écran
    /// de chargement est téléchargée, installée et l'overlay se relance avant d'ouvrir le moindre
    /// overlay de jeu ; décochée, l'écran de chargement se contente de la signaler et le bouton
    /// « Mettre à jour » de cette même section fait le reste à la demande. Une mise à jour
    /// **obligatoire** (`minimumVersion` du manifeste) s'installe dans les deux cas.
    ///
    /// **Locale et non au compte**, comme ses voisines : c'est la machine qui se met à jour, pas le
    /// compte. `#[serde(default = "actif")]` — le défaut d'une mise à jour automatique est d'être
    /// active, une config écrite avant ce champ comprise.
    #[serde(default = "actif")]
    pub auto_update: bool,
    /// **Journal détaillé** — case de la section « Journal » de l'onglet « À propos » (2026-09-18,
    /// constat C6 de `docs/analyse-rgpd.md`). **Décochée par défaut**, et c'est tout l'objet du
    /// réglage.
    ///
    /// Le journal de session ordinaire ne contient plus rien de personnel : ni nom de personnage,
    /// ni pseudonyme de tiers, ni chemin portant le nom d'utilisateur du système, ni code
    /// d'appairage, ni contenu de lot refusé (voir `crate::logging`, `overlay_ingest::privacy`).
    /// Ces informations n'ont pas disparu du code pour autant : elles sont journalisées en
    /// `debug!`, niveau que cette case — et elle seule — active à chaud
    /// (`logging::set_verbose`).
    ///
    /// Autrement dit : le diagnostic fin reste possible, mais il est demandé, pas subi. Le
    /// réglage ne change rien à ce qui est ENVOYÉ (rien de tout cela ne quitte la machine) ; il ne
    /// change que ce qui est ÉCRIT dans un fichier local conservé 14 jours.
    ///
    /// `#[serde(default)]` — `false` : une config écrite avant ce champ n'a évidemment pas
    /// demandé le mode détaillé.
    #[serde(default)]
    pub verbose_log: bool,
    /// Les raccourcis **multicompte** (Inviter / Suivre l'autre personnage, F1/F2 par défaut)
    /// sont-ils actifs ? — case « Activer les raccourcis multicompte » de l'onglet « Raccourcis »
    /// (2026-09-25, voir la doc de module de `shortcuts`). Désactivés, ils ne sont plus
    /// enregistrés : aucune commande n'est plus tapée dans le chat du jeu sur raccourci.
    ///
    /// Hors de la table `[shortcuts]`, qui ne porte que des combinaisons : un drapeau y serait
    /// lu comme une action inconnue par les versions antérieures. Relu et écrit avec elle par
    /// [`Self::shortcuts`] / [`Self::set_shortcuts`].
    ///
    /// **`false` par défaut, y compris pour une config écrite avant ce champ** (décision du
    /// mainteneur, 2026-09-25) : ces raccourcis tapent dans le chat du jeu à la place du joueur,
    /// ce que les CGU d'Ankama nomment — ils ne s'activent que si on les demande, même pour qui
    /// s'en servait avant la case.
    #[serde(default)]
    pub multiaccount_shortcuts: bool,
    /// **Activer les groupes d'éléments suivis** — case « Activer les groupes » de la section
    /// « Suivi » de l'onglet « Paramètres » (2026-09-30). Décochée — le défaut — l'onglet Suivi ne
    /// montre et n'édite que le groupe par défaut, exactement comme avant les groupes ; les autres
    /// groupes sont conservés dans [`Self::watchlist_groups`] et retrouvés en la recochant.
    #[serde(default)]
    pub suivi_groups_enabled: bool,
    /// **Compter au Suivi les objets récupérés de l'Hôtel de vente** — case « Activer la prise en compte des
    /// invendus de l'hôtel de vente » de la section « Suivi » de l'onglet
    /// « Paramètres » (retour utilisateur, 2026-10-05). Transmise au thread Engine
    /// (`engine_thread::EngineCommand::SetTrackHdvRetrievals`), voir
    /// `overlay_engine::Engine::set_track_hdv_retrievals`.
    ///
    /// Décochée — le défaut — récupérer un objet qu'on avait soi-même mis en vente ne fait plus
    /// monter son compteur ; un achat, lui, compte toujours. Locale et non au compte : le site n'a
    /// pas cette option, et le serveur n'accepte que des clés connues.
    #[serde(default)]
    pub suivi_track_hdv_retrievals: bool,
    /// Table `[watchlist_groups]` — les groupes d'éléments suivis et le dernier groupe affiché, voir
    /// [`WatchlistGroupsConfig`].
    ///
    /// **Une table : elle doit suivre tous les champs simples**, et précéder `[shortcuts]` pour la
    /// même raison que celle-ci doit rester dernière (voir sa doc).
    #[serde(default)]
    pub watchlist_groups: WatchlistGroupsConfig,
    /// Table `[shortcuts]` : `clé d'action` -> `combinaison` (`toggle = "Ctrl+Shift+W"`, voir
    /// `shortcuts::ShortcutAction::key`/`shortcuts::Shortcut::label`), alimentée par l'onglet
    /// « Raccourcis » de la fenêtre Options (2026-09-13).
    ///
    /// Volontairement une map de CHAÎNES plutôt que des champs typés : une clé inconnue (config
    /// écrite par une version ultérieure de l'overlay) ou une combinaison illisible (édition à la
    /// main malheureuse) doit être ignorée sans faire échouer la lecture de TOUT le fichier — ce
    /// que des champs typés `Shortcut` interdiraient (`toml::from_str` échouerait d'un bloc, et
    /// l'utilisateur perdrait aussi son `log_path`). La conversion tolérante est faite par
    /// [`ShortcutBindings::from_config`].
    ///
    /// `#[serde(default)]` : même raison que `combat_always_visible` ci-dessus — un `config.toml`
    /// écrit avant ce champ reste lisible (table absente = tous les raccourcis par défaut).
    ///
    /// **Doit rester le DERNIER champ de cette structure** : `toml::to_string_pretty` écrit les
    /// champs dans l'ordre de déclaration, et une table TOML ne peut pas être suivie d'une clé de
    /// racine (`log_path` après `[shortcuts]` appartiendrait à la table). Couvert par
    /// `aller_retour_toml_avec_raccourcis_personnalises`.
    #[serde(default)]
    pub shortcuts: BTreeMap<String, String>,
}

/// **Les groupes d'éléments suivis** (2026-09-30) — table `[watchlist_groups]` de `config.toml`.
///
/// Un groupe est une liste d'éléments suivis, avec un libellé. Un seul est affiché à la fois : le
/// groupe **actif**, dont la liste est celle du compte (clé `watchlist`) et dont les compteurs sont
/// vivants. Le groupe par défaut ([`DEFAULT_GROUP_ID`]) existe toujours, n'a pas de libellé et ne
/// se renomme ni ne se supprime : c'est la liste unique d'avant les groupes.
///
/// Ne porte que des DÉFINITIONS (nom, genre, mode, cible) : les compteurs sont au moteur, voir la
/// doc de module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchlistGroupsConfig {
    /// Le dernier groupe affiché — celui que l'overlay reprend au démarrage, et que « Activer les
    /// groupes » retrouve quand on la recoche. Voir [`Self::effective_active`].
    #[serde(default = "groupe_par_defaut")]
    pub active: String,
    #[serde(default)]
    pub groups: Vec<WatchlistGroupConfig>,
}

impl Default for WatchlistGroupsConfig {
    fn default() -> Self {
        Self {
            active: groupe_par_defaut(),
            groups: Vec::new(),
        }
    }
}

fn groupe_par_defaut() -> String {
    DEFAULT_GROUP_ID.to_string()
}

/// Un groupe d'éléments suivis — voir [`WatchlistGroupsConfig`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchlistGroupConfig {
    pub id: String,
    /// `None` pour le groupe par défaut, et pour lui seul.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default)]
    pub entries: Vec<WatchlistGroupEntry>,
}

/// Une définition d'élément suivi, sans compteur — voir [`WatchlistGroupsConfig`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchlistGroupEntry {
    pub name: String,
    pub kind: WatchlistKind,
    pub mode: WatchlistMode,
    #[serde(default)]
    pub target: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_id: Option<i64>,
}

impl WatchlistGroupEntry {
    pub fn from_entry(entry: &WatchlistEntry) -> Self {
        Self {
            name: entry.name.clone(),
            kind: entry.kind,
            mode: entry.mode,
            target: entry.countdown_target,
            catalog_id: entry.catalog_id,
        }
    }

    /// L'entrée que le moteur et l'onglet Suivi manipulent. Le compteur vaut ce dont part une
    /// entrée neuve : il n'est qu'indicatif ici, le moteur a les vrais.
    pub fn to_entry(&self) -> WatchlistEntry {
        WatchlistEntry {
            name: self.name.clone(),
            kind: self.kind,
            mode: self.mode,
            count: if self.mode == WatchlistMode::Down {
                self.target
            } else {
                0
            },
            countdown_target: self.target,
            catalog_id: self.catalog_id,
        }
    }
}

impl WatchlistGroupsConfig {
    /// Le groupe affiché : le groupe actif quand les groupes sont activés et qu'il existe encore,
    /// le groupe par défaut sinon.
    pub fn effective_active(&self, enabled: bool) -> &str {
        if enabled && self.groups.iter().any(|g| g.id == self.active) {
            &self.active
        } else {
            DEFAULT_GROUP_ID
        }
    }

    /// Les définitions d'un groupe, `None` s'il n'existe pas.
    pub fn definitions(&self, id: &str) -> Option<Vec<WatchlistEntry>> {
        self.groups.iter().find(|g| g.id == id).map(|g| {
            g.entries
                .iter()
                .map(WatchlistGroupEntry::to_entry)
                .collect()
        })
    }

    /// **Recopie la liste affichée dans son groupe** — voir `engine_thread::WatchlistDefinitions`.
    /// Crée le groupe par défaut s'il manque (première ouverture après la mise à jour qui a
    /// introduit les groupes) ; ignore un autre groupe inconnu. Renvoie `true` si quelque chose a
    /// changé, pour ne réécrire le fichier qu'à bon escient.
    pub fn set_definitions(&mut self, id: &str, entries: &[WatchlistEntry]) -> bool {
        let entries: Vec<WatchlistGroupEntry> = entries
            .iter()
            .map(WatchlistGroupEntry::from_entry)
            .collect();
        if let Some(group) = self.groups.iter_mut().find(|g| g.id == id) {
            if group.entries == entries {
                return false;
            }
            group.entries = entries;
            return true;
        }
        if id != DEFAULT_GROUP_ID {
            return false;
        }
        self.groups.insert(
            0,
            WatchlistGroupConfig {
                id: DEFAULT_GROUP_ID.to_string(),
                label: None,
                entries,
            },
        );
        true
    }
}

/// Valeur par défaut des drapeaux de fonctionnalité — **une fonction, parce que
/// `#[serde(default)]` ne sait produire que `bool::default()`, c'est-à-dire `false`**. Voir
/// `OverlayConfig::suivi_enabled` : le défaut d'une fonctionnalité est d'être active.
/// Défaut `serde` des quatre volumes — voir `OverlayConfig::turn_notification_volume`.
fn volume_plein() -> u8 {
    crate::alert_sound::VOLUME_DEFAULT
}

fn actif() -> bool {
    true
}

impl Default for OverlayConfig {
    /// Écrit à la main, et non dérivé, pour la seule raison des drapeaux de fonctionnalité :
    /// `bool::default()` vaut `false`, alors qu'une fonctionnalité non réglée est ACTIVE. Tous les
    /// autres champs gardent le défaut que la dérivation leur donnait.
    fn default() -> Self {
        Self {
            log_path: None,
            combat_always_visible: false,
            combat_on_right: false,
            combat_position_y: None,
            combat_locked: false,
            combat_collapsed: false,
            chat_alert_duration_seconds: None,
            chat_alert_manual_close: false,
            countdown_alert_duration_seconds: None,
            countdown_alert_manual_close: false,
            turn_notification: false,
            turn_notification_muted: false,
            suivi_enabled: actif(),
            alerts_enabled: actif(),
            chat_enabled: actif(),
            combat_enabled: actif(),
            spells_enabled: actif(),
            recap_enabled: actif(),
            recap_duration_enabled: actif(),
            recap_fights_enabled: actif(),
            recap_challenges_enabled: actif(),
            suivi_remove_on_complete: actif(),
            suivi_completion_animation: actif(),
            recap_resume_enabled: actif(),
            recap_resume_minutes: None,
            recap_position_x: None,
            recap_position_y: None,
            click_through_position_x: None,
            click_through_position_y: None,
            watchlist_position_x: None,
            watchlist_position_y: None,
            watchlist_vertical: false,
            recap_locked: actif(),
            quest_position_x: None,
            quest_position_y: None,
            quest_locked: actif(),
            quest_compact: false,
            suivi_alert_muted: false,
            chat_alert_muted: false,
            turn_notification_volume: volume_plein(),
            suivi_alert_volume: volume_plein(),
            loot_alert_volume: volume_plein(),
            chat_alert_volume: volume_plein(),
            auto_update: actif(),
            verbose_log: false,
            multiaccount_shortcuts: false,
            suivi_groups_enabled: false,
            suivi_track_hdv_retrievals: false,
            watchlist_groups: WatchlistGroupsConfig::default(),
            shortcuts: BTreeMap::new(),
        }
    }
}

impl OverlayConfig {
    /// Raccourcis effectifs de cette config — défauts inclus pour toute action absente/illisible,
    /// voir [`ShortcutBindings::from_config`].
    pub fn shortcuts(&self) -> ShortcutBindings {
        let mut bindings = ShortcutBindings::from_config(&self.shortcuts);
        bindings.set_multiaccount_enabled(self.multiaccount_shortcuts);
        bindings
    }

    /// Remplace la table `[shortcuts]` par l'intégralité de `bindings` — appelée à la validation de
    /// la fenêtre Options (voir `panels::options_modal`), jamais à chaque frame.
    pub fn set_shortcuts(&mut self, bindings: &ShortcutBindings) {
        self.shortcuts = bindings.to_config();
        self.multiaccount_shortcuts = bindings.multiaccount_enabled();
    }

    /// Réglages de la carte de chat effectifs — défaut pour une config qui ne les porte pas.
    pub fn chat_toast(&self) -> crate::panels::chat_tab::ChatToastSettings {
        let mut toast = crate::panels::chat_tab::ChatToastSettings {
            manual_close: self.chat_alert_manual_close,
            ..Default::default()
        };
        if let Some(seconds) = self.chat_alert_duration_seconds {
            toast.set_duration(seconds);
        }
        toast
    }

    /// Reporte les réglages de la carte de chat dans la config.
    pub fn set_chat_toast(&mut self, toast: crate::panels::chat_tab::ChatToastSettings) {
        self.chat_alert_duration_seconds = Some(toast.duration_seconds);
        self.chat_alert_manual_close = toast.manual_close;
    }

    /// Réglages de la carte de décompte effectifs — défaut pour une config qui ne les porte pas,
    /// exactement comme [`Self::chat_toast`].
    pub fn countdown_toast(&self) -> crate::panels::suivi_tab::CountdownToastSettings {
        let mut toast = crate::panels::suivi_tab::CountdownToastSettings {
            manual_close: self.countdown_alert_manual_close,
            ..Default::default()
        };
        if let Some(seconds) = self.countdown_alert_duration_seconds {
            toast.set_duration(seconds);
        }
        toast
    }

    /// Reporte les réglages de la carte de décompte dans la config.
    pub fn set_countdown_toast(&mut self, toast: crate::panels::suivi_tab::CountdownToastSettings) {
        self.countdown_alert_duration_seconds = Some(toast.duration_seconds);
        self.countdown_alert_manual_close = toast.manual_close;
    }

    /// Ce que devient un suivi complété, d'après cette config — voir
    /// [`crate::panels::suivi_tab::CompletionSettings`].
    pub fn completion(&self) -> crate::panels::suivi_tab::CompletionSettings {
        crate::panels::suivi_tab::CompletionSettings {
            remove: self.suivi_remove_on_complete,
            animate: self.suivi_completion_animation,
        }
    }

    /// Reporte les deux réglages de complétion dans la config.
    pub fn set_completion(&mut self, completion: crate::panels::suivi_tab::CompletionSettings) {
        self.suivi_remove_on_complete = completion.remove;
        self.suivi_completion_animation = completion.animate;
    }

    /// Le réglage de reprise de la session du Récap effectif — défaut pour une config qui ne le
    /// porte pas, exactement comme [`Self::countdown_toast`].
    pub fn recap_resume(&self) -> crate::recap_session::ResumeSettings {
        let mut resume = crate::recap_session::ResumeSettings {
            enabled: self.recap_resume_enabled,
            ..Default::default()
        };
        if let Some(minutes) = self.recap_resume_minutes {
            resume.set_minutes(minutes);
        }
        resume
    }

    /// Reporte le réglage de reprise de la session du Récap dans la config.
    pub fn set_recap_resume(&mut self, resume: crate::recap_session::ResumeSettings) {
        self.recap_resume_enabled = resume.enabled;
        self.recap_resume_minutes = Some(resume.minutes);
    }

    /// Où l'utilisateur a posé la bande Récap, `None` tant qu'il ne l'a pas déplacée — voir
    /// [`Self::recap_position_x`].
    ///
    /// **Les deux coordonnées ou aucune** : une config à moitié écrite (édition à la main
    /// malheureuse, fichier tronqué) retombe sur l'ancrage d'origine plutôt que de coller la
    /// bande contre un bord, et surtout plutôt que de faire échouer la lecture de tout le
    /// fichier — la même tolérance que la table `[shortcuts]`.
    pub fn recap_position(&self) -> Option<(i32, i32)> {
        self.recap_position_x.zip(self.recap_position_y)
    }

    /// Reporte la position de la bande Récap dans la config — `None` efface les deux clés et
    /// rend son ancrage d'origine à la bande (bouton de retour de la bande, et aimantation du
    /// glisser-déposer). Appelée au relâchement du bouton de la souris, jamais à chaque frame.
    pub fn set_recap_position(&mut self, position: Option<(i32, i32)>) {
        (self.recap_position_x, self.recap_position_y) = match position {
            Some((x, y)) => (Some(x), Some(y)),
            None => (None, None),
        };
    }

    /// Position du bouton œil, ou `None` s'il n'a jamais été déplacé — voir
    /// [`Self::click_through_position_x`]. Même politique que [`Self::recap_position`] : une
    /// seule des deux coordonnées ne fait pas une position.
    pub fn click_through_position(&self) -> Option<(i32, i32)> {
        self.click_through_position_x
            .zip(self.click_through_position_y)
    }

    /// Reporte la position du bouton œil — `None` efface les deux clés (aimantation à l'ancrage
    /// d'origine). Appelée au relâchement du bouton de la souris, jamais à chaque frame.
    pub fn set_click_through_position(&mut self, position: Option<(i32, i32)>) {
        (self.click_through_position_x, self.click_through_position_y) = match position {
            Some((x, y)) => (Some(x), Some(y)),
            None => (None, None),
        };
    }

    /// Position du suivi des quêtes, ou `None` s'il n'a jamais été déplacé.
    pub fn quest_position(&self) -> Option<(i32, i32)> {
        self.quest_position_x.zip(self.quest_position_y)
    }

    /// Reporte la position du suivi des quêtes — `None` efface les deux clés.
    pub fn set_quest_position(&mut self, position: Option<(i32, i32)>) {
        (self.quest_position_x, self.quest_position_y) = match position {
            Some((x, y)) => (Some(x), Some(y)),
            None => (None, None),
        };
    }

    /// Position du bandeau Suivi, ou `None` s'il n'a jamais été déplacé — voir
    /// [`Self::watchlist_position_x`]. Même politique que [`Self::recap_position`].
    pub fn watchlist_position(&self) -> Option<(i32, i32)> {
        self.watchlist_position_x.zip(self.watchlist_position_y)
    }

    /// Reporte la position du bandeau Suivi — `None` efface les deux clés (retour à l'ancrage
    /// d'origine). Appelée au relâchement ou à la confirmation du replacement, jamais à chaque
    /// frame.
    pub fn set_watchlist_position(&mut self, position: Option<(i32, i32)>) {
        (self.watchlist_position_x, self.watchlist_position_y) = match position {
            Some((x, y)) => (Some(x), Some(y)),
            None => (None, None),
        };
    }

    /// Les trois interrupteurs de fonctionnalité de cette config — voir
    /// [`crate::panels::feature_switch::FeatureToggles`], qui les fait voyager ensemble jusqu'au
    /// thread Engine. Les champs restent PLATS dans le TOML (`suivi_enabled = false`) : un fichier
    /// qu'on ouvre à la main se lit mieux sans table intermédiaire, et une table ne pourrait de
    /// toute façon pas se glisser avant `[shortcuts]` sans déplacer les clés de racine.
    pub fn features(&self) -> crate::panels::feature_switch::FeatureToggles {
        crate::panels::feature_switch::FeatureToggles {
            suivi: self.suivi_enabled,
            alerts: self.alerts_enabled,
            chat: self.chat_enabled,
            combat: self.combat_enabled,
            spells: self.spells_enabled,
            recap: self.recap_enabled,
            recap_cells: crate::panels::recap::RecapCells {
                duration: self.recap_duration_enabled,
                fights: self.recap_fights_enabled,
                challenges: self.recap_challenges_enabled,
            },
        }
    }

    /// Reporte les trois interrupteurs dans la config — appelée à la validation de la fenêtre
    /// Options, jamais à chaque frame.
    pub fn set_features(&mut self, features: crate::panels::feature_switch::FeatureToggles) {
        self.suivi_enabled = features.suivi;
        self.alerts_enabled = features.alerts;
        self.chat_enabled = features.chat;
        self.combat_enabled = features.combat;
        self.spells_enabled = features.spells;
        self.recap_enabled = features.recap;
        self.recap_duration_enabled = features.recap_cells.duration;
        self.recap_fights_enabled = features.recap_cells.fights;
        self.recap_challenges_enabled = features.recap_cells.challenges;
    }

    /// Les deux sourdines de cette config — voir [`crate::panels::notifications::AlertMutes`], qui les
    /// fait voyager ensemble jusqu'au thread Engine comme `features` fait pour les interrupteurs.
    /// Champs PLATS dans le TOML pour la même raison qu'eux.
    pub fn alert_mutes(&self) -> crate::panels::notifications::AlertMutes {
        crate::panels::notifications::AlertMutes {
            suivi: self.suivi_alert_muted,
            chat: self.chat_alert_muted,
        }
    }

    /// Reporte les deux sourdines dans la config — appelée à la validation de la fenêtre Options,
    /// jamais à chaque frame.
    pub fn set_alert_mutes(&mut self, mutes: crate::panels::notifications::AlertMutes) {
        self.suivi_alert_muted = mutes.suivi;
        self.chat_alert_muted = mutes.chat;
    }

    /// Les quatre volumes de cette config, **bornés** — voir [`Self::turn_notification_volume`].
    pub fn alert_volumes(&self) -> crate::alert_sound::AlertVolumes {
        crate::alert_sound::AlertVolumes {
            turn: self.turn_notification_volume,
            suivi: self.suivi_alert_volume,
            alertes: self.loot_alert_volume,
            chat: self.chat_alert_volume,
        }
        .clamped()
    }

    /// Reporte les quatre volumes dans la config — appelée à la validation de la fenêtre Options.
    pub fn set_alert_volumes(&mut self, volumes: crate::alert_sound::AlertVolumes) {
        let volumes = volumes.clamped();
        self.turn_notification_volume = volumes.turn;
        self.suivi_alert_volume = volumes.suivi;
        self.loot_alert_volume = volumes.alertes;
        self.chat_alert_volume = volumes.chat;
    }
}

/// Nom de projet — suffixe `-test` sous `cfg(test)`, comme dans `overlay_sync` et
/// `overlay_engine` : un test qui écrit — ou qui efface — ne doit jamais atteindre le dossier réel
/// de la personne qui lance la suite.
#[cfg(not(test))]
const APP_NAME: &str = "wakfu-companion-overlay";
#[cfg(test)]
const APP_NAME: &str = "wakfu-companion-overlay-test";

/// **La racine de `config.toml` et des gabarits de tour** — la même que tout le reste de l'overlay
/// depuis le 2026-09-19 (`overlay_engine::app_dirs`, constat C13 de `docs/analyse-rgpd.md`) ;
/// publique pour `crate::local_data` et `turn_watch::templates::data_dir`.
pub fn project_dirs() -> Option<directories::ProjectDirs> {
    overlay_engine::app_dirs::project_dirs(APP_NAME)
}

/// L'ancienne racine de ce module (`%APPDATA%\Oumbra\wakfu-companion-overlay` sous Windows,
/// jusqu'au 2026-09-19) — pour [`migrate_legacy_root`] et l'effacement complet, rien d'autre.
pub fn legacy_project_dirs() -> Option<directories::ProjectDirs> {
    overlay_engine::app_dirs::legacy_project_dirs(APP_NAME)
}

/// Le dossier propre de l'ancienne racine, en chemin absolu — `None` sous Linux, où elle se
/// confond avec la racine actuelle (voir `overlay_engine::app_dirs::own_root`).
pub fn legacy_root() -> Option<PathBuf> {
    legacy_project_dirs().and_then(|dirs| overlay_engine::app_dirs::own_root(&dirs))
}

/// Le dossier propre de la racine actuelle (`%APPDATA%\wakfu-companion-overlay` sous Windows,
/// `None` sous Linux) — pour que l'effacement complet ne laisse pas ce dossier vide derrière lui.
pub fn own_root() -> Option<PathBuf> {
    project_dirs().and_then(|dirs| overlay_engine::app_dirs::own_root(&dirs))
}

fn config_file() -> Option<PathBuf> {
    project_dirs().map(|dirs| dirs.config_dir().join("config.toml"))
}

/// **Déplace ce que l'ancienne racine contenait vers la racine unique, puis la supprime** — à
/// appeler au démarrage, avant [`load`]. Constat C13 (2026-09-19) : sous Windows, `config.toml`
/// et `turn-templates/` vivaient sous `%APPDATA%\Oumbra\wakfu-companion-overlay\`, tout le reste
/// sous `%APPDATA%\wakfu-companion-overlay\`. Sous Linux les deux racines se confondent et il
/// n'y a rien à faire ; une installation neuve non plus (ancienne racine absente).
///
/// Best-effort comme le reste du module : un déplacement qui échoue est journalisé et l'ancien
/// fichier reste où il est — l'overlay repart alors avec les réglages par défaut plutôt que de
/// refuser de démarrer. Ce qui existe déjà à destination gagne (une migration antérieure, ou un
/// overlay plus récent qui a déjà écrit là), l'ancien exemplaire est alors simplement supprimé.
pub fn migrate_legacy_root() {
    let (Some(legacy), Some(current)) = (legacy_project_dirs(), project_dirs()) else {
        return;
    };
    // Chemins ABSOLUS (voir `overlay_engine::app_dirs::own_root`) ; sous Linux, pas de racine
    // propre à migrer : les deux triplets donnent les mêmes dossiers XDG.
    let (Some(legacy_root), Some(current_root)) = (legacy_root(), own_root()) else {
        return;
    };
    if legacy_root == current_root || !legacy_root.exists() {
        return;
    }
    let legacy_root = legacy_root.as_path();
    let moves = [
        (
            legacy.config_dir().join("config.toml"),
            current.config_dir().join("config.toml"),
        ),
        (
            legacy.data_dir().join("turn-templates"),
            current.data_dir().join("turn-templates"),
        ),
    ];
    migrate_paths(legacy_root, &moves);
}

/// Le geste de [`migrate_legacy_root`] sur des chemins explicites — testable sur un dossier
/// temporaire. `legacy_root` n'est supprimée que si chaque déplacement a réussi.
fn migrate_paths(legacy_root: &std::path::Path, moves: &[(PathBuf, PathBuf)]) {
    let mut failed = false;
    for (from, to) in moves {
        if !from.exists() {
            continue;
        }
        if to.exists() {
            tracing::info!(
                "[config] {} existe déjà, l'ancien exemplaire {} est abandonné.",
                to.display(),
                from.display()
            );
            continue;
        }
        let moved = to
            .parent()
            .map(std::fs::create_dir_all)
            .transpose()
            .and_then(|_| std::fs::rename(from, to));
        match moved {
            Ok(()) => tracing::info!(
                "[config] {} déplacé vers {} (racine unique, constat C13).",
                from.display(),
                to.display()
            ),
            Err(err) => {
                failed = true;
                tracing::warn!(
                    "[config] {} non déplacé vers {} : {err} — laissé en place.",
                    from.display(),
                    to.display()
                );
            }
        }
    }
    if failed {
        return;
    }
    match std::fs::remove_dir_all(legacy_root) {
        Ok(()) => {
            tracing::info!(
                "[config] ancienne racine {} supprimée.",
                legacy_root.display()
            );
            // `%APPDATA%\Oumbra\` ne contenait que nous : il part s'il est vide, et reste sinon.
            if let Some(parent) = legacy_root.parent() {
                let _ = std::fs::remove_dir(parent);
            }
        }
        Err(err) => tracing::warn!(
            "[config] ancienne racine {} non supprimée : {err}",
            legacy_root.display()
        ),
    }
}

/// Charge la config persistée — `OverlayConfig::default()` (donc `log_path: None`) au tout premier
/// lancement (fichier absent) ou si sa lecture/son parsing échoue : jamais fatal, voir doc de
/// module.
pub fn load() -> OverlayConfig {
    let Some(path) = config_file() else {
        tracing::warn!(
            "[config] répertoire de configuration introuvable — réglages non persistés cette session."
        );
        return OverlayConfig::default();
    };
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return OverlayConfig::default(),
        Err(err) => {
            tracing::warn!(
                "[config] échec de lecture de {} ({err}) — réglages par défaut.",
                path.display()
            );
            return OverlayConfig::default();
        }
    };
    match toml::from_str(&raw) {
        Ok(config) => config,
        Err(err) => {
            tracing::warn!(
                "[config] échec de lecture de {} ({err}) — réglages par défaut.",
                path.display()
            );
            OverlayConfig::default()
        }
    }
}

/// Sauvegarde `config` sur disque — best-effort (voir doc de module), crée le répertoire parent
/// si besoin. Appelée à la validation de la modale Options, et jamais à chaque frame (voir
/// `panels::options_modal::OptionsModalAction::Validate`).
pub fn save(config: &OverlayConfig) {
    let Some(path) = config_file() else {
        tracing::warn!(
            "[config] répertoire de configuration introuvable — réglages non sauvegardés."
        );
        return;
    };
    if let Some(parent) = path.parent() {
        if let Err(err) = std::fs::create_dir_all(parent) {
            tracing::warn!(
                "[config] échec de création de {} ({err}) — réglages non sauvegardés.",
                parent.display()
            );
            return;
        }
    }
    let raw = match toml::to_string_pretty(config) {
        Ok(raw) => raw,
        Err(err) => {
            tracing::warn!("[config] échec de sérialisation ({err}) — réglages non sauvegardés.");
            return;
        }
    };
    if let Err(err) = std::fs::write(&path, raw) {
        tracing::warn!(
            "[config] échec d'écriture de {} ({err}) — réglages non sauvegardés.",
            path.display()
        );
    }
}

/// Résout le chemin de `wakfu.log` à utiliser au démarrage — voir doc de module pour l'ordre de
/// priorité. Partagée par `main.rs` (Windows) et `bin/wakfu-companion-overlay-x11.rs` (Linux), qui
/// appellent chacun `env::args().nth(1)` pour l'argument CLI (rien d'OS-spécifique là-dedans, mais
/// `std::env::args` reste appelé au point d'entrée de chaque binaire plutôt qu'ici, pour ne pas
/// faire dépendre ce module de la façon dont chaque binaire construit ses arguments).
///
/// L'échec de toute résolution (aucun argument, rien en config, découverte automatique
/// infructueuse) n'est PAS traité ici — voir la doc de `overlay_ingest::discovery::discover` :
/// c'est à l'appelant de décider (message d'erreur + sortie côté CLI headless historique, futur
/// sélecteur de fichier de la modale Options côté UI).
pub fn resolve_log_path(cli_arg: Option<PathBuf>, config: &OverlayConfig) -> Option<PathBuf> {
    cli_arg
        .or_else(|| config.log_path.clone())
        .or_else(overlay_ingest::discovery::discover)
}

#[cfg(test)]
mod tests {
    /// La migration de l'ancienne racine : ce qui existe est déplacé, ce qui existe déjà à
    /// destination gagne, et l'ancienne racine part avec son parent s'il est vide.
    #[test]
    fn l_ancienne_racine_est_migree_puis_supprimee() {
        let base = std::env::temp_dir().join(format!("overlay-migration-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let legacy_root = base.join("Oumbra").join("app");
        let current_root = base.join("app");
        std::fs::create_dir_all(legacy_root.join("config")).unwrap();
        std::fs::create_dir_all(legacy_root.join("data").join("turn-templates")).unwrap();
        std::fs::write(legacy_root.join("config").join("config.toml"), "ancien").unwrap();
        std::fs::write(
            legacy_root
                .join("data")
                .join("turn-templates")
                .join("Perso.png"),
            b"png",
        )
        .unwrap();
        // Le fichier de compteurs a déjà été écrit dans la racine courante : il gagne.
        std::fs::create_dir_all(current_root.join("data")).unwrap();
        std::fs::write(current_root.join("data").join("garde.json"), "courant").unwrap();

        let moves = [
            (
                legacy_root.join("config").join("config.toml"),
                current_root.join("config").join("config.toml"),
            ),
            (
                legacy_root.join("data").join("turn-templates"),
                current_root.join("data").join("turn-templates"),
            ),
            (
                legacy_root.join("data").join("absent"),
                current_root.join("data").join("absent"),
            ),
        ];
        super::migrate_paths(&legacy_root, &moves);

        assert_eq!(
            std::fs::read_to_string(current_root.join("config").join("config.toml")).unwrap(),
            "ancien"
        );
        assert!(current_root
            .join("data")
            .join("turn-templates")
            .join("Perso.png")
            .is_file());
        assert_eq!(
            std::fs::read_to_string(current_root.join("data").join("garde.json")).unwrap(),
            "courant",
            "ce qui vivait déjà dans la racine courante est intact"
        );
        assert!(!legacy_root.exists(), "l'ancienne racine doit partir");
        assert!(
            !base.join("Oumbra").exists(),
            "son parent, vide, part avec elle"
        );

        // Une destination déjà présente gagne : l'ancien exemplaire est abandonné, pas fusionné.
        std::fs::create_dir_all(legacy_root.join("config")).unwrap();
        std::fs::write(
            legacy_root.join("config").join("config.toml"),
            "encore plus ancien",
        )
        .unwrap();
        super::migrate_paths(&legacy_root, &moves[..1]);
        assert_eq!(
            std::fs::read_to_string(current_root.join("config").join("config.toml")).unwrap(),
            "ancien"
        );
        assert!(!legacy_root.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    use super::*;

    #[test]
    fn resolve_priorise_argument_cli() {
        let config = OverlayConfig {
            log_path: Some(PathBuf::from("/config/wakfu.log")),
            ..Default::default()
        };
        let resolved = resolve_log_path(Some(PathBuf::from("/cli/wakfu.log")), &config);
        assert_eq!(resolved, Some(PathBuf::from("/cli/wakfu.log")));
    }

    #[test]
    fn resolve_retombe_sur_la_config_sans_argument_cli() {
        let config = OverlayConfig {
            log_path: Some(PathBuf::from("/config/wakfu.log")),
            ..Default::default()
        };
        let resolved = resolve_log_path(None, &config);
        assert_eq!(resolved, Some(PathBuf::from("/config/wakfu.log")));
    }

    /// Une config écrite AVANT l'existence de la table `[shortcuts]` doit rester lisible — sans
    /// `#[serde(default)]` sur ce champ, elle ferait échouer `toml::from_str` et l'utilisateur
    /// perdrait son `log_path` au premier lancement de la nouvelle version.
    /// Les réglages de la carte de chat font l'aller-retour, et une config qui ne les porte pas
    /// retombe sur le défaut sans faire échouer la lecture.
    #[test]
    fn aller_retour_des_reglages_de_carte_de_chat() {
        let mut config = OverlayConfig::default();
        assert_eq!(
            config.chat_toast(),
            crate::panels::chat_tab::ChatToastSettings::default()
        );
        config.set_chat_toast(crate::panels::chat_tab::ChatToastSettings {
            duration_seconds: 7.5,
            manual_close: true,
        });
        let raw = toml::to_string_pretty(&config).expect("sérialisation");
        let relu: OverlayConfig = toml::from_str(&raw).expect("relecture");
        assert_eq!(relu.chat_toast().duration_seconds, 7.5);
        assert!(relu.chat_toast().manual_close);
    }

    /// Le défaut d'une fonctionnalité est d'être ACTIVE — y compris pour un `config.toml` écrit
    /// avant l'existence de ces clés (`#[serde(default = "actif")]`, voir le champ). Sans cette
    /// fonction de défaut, `#[serde(default)]` les mettrait à `false` et couperait Suivi, Alertes,
    /// Recherche, le panneau de combat et le suivi des sorts chez tous ceux qui les utilisent
    /// déjà.
    #[test]
    fn fonctionnalites_actives_par_defaut() {
        let neuve = OverlayConfig::default();
        assert!(neuve.suivi_enabled);
        assert!(neuve.alerts_enabled);
        assert!(neuve.chat_enabled);
        assert!(neuve.combat_enabled);
        assert!(neuve.spells_enabled);
        assert_eq!(
            neuve.features(),
            crate::panels::feature_switch::FeatureToggles::default()
        );

        let ancienne: OverlayConfig =
            toml::from_str("log_path = \"/config/wakfu.log\"").expect("ancienne config lisible");
        assert!(ancienne.suivi_enabled);
        assert!(ancienne.alerts_enabled);
        assert!(ancienne.chat_enabled);
        assert!(ancienne.combat_enabled);
        assert!(ancienne.spells_enabled);
    }

    /// Le jalon `autostart_initialized` des versions du 2026-09-16 au 2026-09-19 (démarrage
    /// automatique inscrit d'office, retiré pour le constat C12) est ignoré à la lecture et ne
    /// ressort pas à l'écriture : une config qui le porte reste lisible et s'en débarrasse à la
    /// prochaine sauvegarde (voir `crate::autostart`).
    #[test]
    fn l_ancien_jalon_du_demarrage_automatique_est_ignore() {
        let ancienne: OverlayConfig =
            toml::from_str("log_path = \"/config/wakfu.log\"\nautostart_initialized = true")
                .expect("ancienne config lisible");
        let raw = toml::to_string_pretty(&ancienne).expect("sérialisation");
        assert!(!raw.contains("autostart_initialized"));
    }

    /// Une fonctionnalité coupée le reste après un aller-retour sur disque : c'est tout l'intérêt
    /// de la persister.
    #[test]
    fn aller_retour_des_fonctionnalites_coupees() {
        let config = OverlayConfig {
            suivi_enabled: false,
            chat_enabled: false,
            spells_enabled: false,
            ..Default::default()
        };
        let raw = toml::to_string_pretty(&config).expect("sérialisation");
        let relu: OverlayConfig = toml::from_str(&raw).expect("relecture");
        assert!(!relu.suivi_enabled);
        assert!(relu.alerts_enabled);
        assert!(!relu.chat_enabled);
        // Le détail des combats reste actif, seul le suivi des sorts est coupé : les deux cases
        // de la section « Combat » sont bien deux clés distinctes.
        assert!(relu.combat_enabled);
        assert!(!relu.spells_enabled);
        assert!(!relu.features().spells_visible());
    }

    /// Les trois cases de la bande Récap sont trois clés distinctes, persistées et relues telles
    /// quelles ; une config d'avant leur existence les retrouve toutes cochées.
    #[test]
    fn aller_retour_des_cases_du_recap() {
        let mut config = OverlayConfig::default();
        config.set_features(crate::panels::feature_switch::FeatureToggles {
            recap_cells: crate::panels::recap::RecapCells {
                duration: false,
                fights: true,
                challenges: false,
            },
            ..Default::default()
        });
        let raw = toml::to_string_pretty(&config).expect("sérialisation");
        let relu: OverlayConfig = toml::from_str(&raw).expect("relecture");
        assert!(relu.recap_enabled);
        assert!(!relu.recap_duration_enabled);
        assert!(relu.recap_fights_enabled);
        assert!(!relu.recap_challenges_enabled);
        assert_eq!(
            relu.features().recap_cells,
            crate::panels::recap::RecapCells {
                duration: false,
                fights: true,
                challenges: false,
            }
        );
        let ancienne: OverlayConfig = toml::from_str("recap_enabled = false\n").expect("relecture");
        assert!(!ancienne.recap_enabled);
        assert_eq!(
            ancienne.features().recap_cells,
            crate::panels::recap::RecapCells::default()
        );
    }

    /// **Le suivi des sorts coupé se retrouve tel quel**, même si le détail des combats l'éteint
    /// entre-temps : c'est `FeatureToggles::spells_visible` qui combine les deux, la config
    /// garde les deux cases séparément (voir le champ `spells_enabled`).
    #[test]
    fn detail_des_combats_coupe_garde_la_case_des_sorts() {
        let mut config = OverlayConfig::default();
        config.set_features(crate::panels::feature_switch::FeatureToggles {
            combat: false,
            ..Default::default()
        });
        let raw = toml::to_string_pretty(&config).expect("sérialisation");
        let relu: OverlayConfig = toml::from_str(&raw).expect("relecture");
        assert!(!relu.combat_enabled);
        assert!(relu.spells_enabled);
        assert!(!relu.features().spells_visible());
    }

    /// **Le défaut d'une sourdine est d'être levée** — `false` des deux côtés, y compris pour un
    /// `config.toml` écrit avant ces deux clés : personne ne doit perdre le son d'une alerte au
    /// premier lancement de cette version. Coupée, elle le reste après un aller-retour sur disque.
    #[test]
    fn aller_retour_des_sourdines() {
        let neuve = OverlayConfig::default();
        assert_eq!(
            neuve.alert_mutes(),
            crate::panels::notifications::AlertMutes::default()
        );
        assert!(!neuve.suivi_alert_muted);
        assert!(!neuve.chat_alert_muted);

        let ancienne: OverlayConfig =
            toml::from_str("log_path = \"/config/wakfu.log\"").expect("ancienne config lisible");
        assert!(!ancienne.suivi_alert_muted);
        assert!(!ancienne.chat_alert_muted);

        let mut config = OverlayConfig::default();
        config.set_alert_mutes(crate::panels::notifications::AlertMutes {
            suivi: true,
            chat: false,
        });
        let raw = toml::to_string_pretty(&config).expect("sérialisation");
        let relu: OverlayConfig = toml::from_str(&raw).expect("relecture");
        assert!(relu.alert_mutes().suivi);
        assert!(!relu.alert_mutes().chat);
    }

    /// **Un volume jamais réglé est plein** — y compris dans un `config.toml` écrit avant ces
    /// clés : personne n'entend ses alertes baisser en installant cette version. Réglé, il survit
    /// à un aller-retour sur disque ; retouché à la main hors bornes, il est relu borné.
    #[test]
    fn aller_retour_des_volumes() {
        use crate::alert_sound::AlertVolumes;
        assert_eq!(
            OverlayConfig::default().alert_volumes(),
            AlertVolumes::default()
        );
        let ancienne: OverlayConfig =
            toml::from_str("log_path = \"/config/wakfu.log\"").expect("ancienne config lisible");
        assert_eq!(ancienne.alert_volumes(), AlertVolumes::default());

        let mut config = OverlayConfig::default();
        let reglés = AlertVolumes {
            turn: 30,
            suivi: 1,
            alertes: 65,
            chat: 100,
        };
        config.set_alert_volumes(reglés);
        let raw = toml::to_string_pretty(&config).expect("sérialisation");
        let relu: OverlayConfig = toml::from_str(&raw).expect("relecture");
        assert_eq!(relu.alert_volumes(), reglés);

        let retouchée: OverlayConfig =
            toml::from_str("turn_notification_volume = 0\nchat_alert_volume = 250")
                .expect("config retouchée lisible");
        assert_eq!(retouchée.alert_volumes().turn, 1);
        assert_eq!(retouchée.alert_volumes().chat, 100);
    }

    #[test]
    fn config_sans_table_de_raccourcis_reste_lisible() {
        let config: OverlayConfig =
            toml::from_str("log_path = \"/config/wakfu.log\"").expect("ancienne config lisible");
        assert_eq!(config.log_path, Some(PathBuf::from("/config/wakfu.log")));
        assert_eq!(config.shortcuts(), ShortcutBindings::default());
    }

    /// Aller-retour par le FORMAT réellement écrit sur disque (`to_string_pretty`, voir `save`) :
    /// les clés de racine doivent rester AVANT la table `[shortcuts]`, sinon le fichier relu
    /// rattacherait `log_path` à la table — voir la doc du champ.
    #[test]
    fn aller_retour_toml_avec_raccourcis_personnalises() {
        let mut config = OverlayConfig {
            log_path: Some(PathBuf::from("/config/wakfu.log")),
            combat_always_visible: true,
            ..Default::default()
        };
        let mut bindings = ShortcutBindings::default();
        bindings.set(
            crate::shortcuts::ShortcutAction::Options,
            crate::shortcuts::Shortcut::parse("Ctrl+Alt+K").expect("combinaison de test valide"),
        );
        bindings.set_multiaccount_enabled(true);
        config.set_shortcuts(&bindings);

        let raw = toml::to_string_pretty(&config).expect("sérialisation");
        let relu: OverlayConfig = toml::from_str(&raw).expect("relecture");
        assert_eq!(relu, config);
        assert_eq!(relu.shortcuts(), bindings);
        assert!(relu.shortcuts().multiaccount_enabled());
    }

    /// Les groupes d'éléments suivis tiennent dans le TOML entre les champs simples et
    /// `[shortcuts]`, et en ressortent intacts.
    #[test]
    fn aller_retour_toml_avec_groupes_de_suivi() {
        let mut config = OverlayConfig {
            suivi_groups_enabled: true,
            ..Default::default()
        };
        let entree = WatchlistEntry {
            name: "Blé".into(),
            kind: WatchlistKind::Item,
            mode: WatchlistMode::Goal,
            count: 12,
            countdown_target: 100,
            catalog_id: Some(42),
        };
        assert!(config
            .watchlist_groups
            .set_definitions(DEFAULT_GROUP_ID, std::slice::from_ref(&entree)));
        config.watchlist_groups.groups.push(WatchlistGroupConfig {
            id: "g1".into(),
            label: Some("Métier Paysan".into()),
            entries: vec![WatchlistGroupEntry::from_entry(&entree)],
        });
        config.watchlist_groups.active = "g1".into();
        config
            .shortcuts
            .insert("toggle".into(), "Ctrl+Shift+W".into());

        let raw = toml::to_string_pretty(&config).expect("sérialisation");
        let relu: OverlayConfig = toml::from_str(&raw).expect("relecture");
        assert_eq!(relu, config);
        assert_eq!(relu.watchlist_groups.effective_active(true), "g1");
        assert_eq!(
            relu.watchlist_groups.effective_active(false),
            DEFAULT_GROUP_ID
        );
        // Le compteur n'est pas stocké : l'entrée relue part de sa valeur de départ.
        assert_eq!(relu.watchlist_groups.definitions("g1").unwrap()[0].count, 0);
    }

    /// Une config écrite avant les groupes : groupes désactivés, aucun groupe, défaut actif.
    #[test]
    fn groupes_de_suivi_absents_d_une_config_ancienne() {
        let relu: OverlayConfig = toml::from_str("combat_always_visible = true\n").unwrap();
        assert!(!relu.suivi_groups_enabled);
        // Le retrait HDV (2026-10-05) non plus : une config ancienne ne le compte pas.
        assert!(!relu.suivi_track_hdv_retrievals);
        assert!(relu.watchlist_groups.groups.is_empty());
        assert_eq!(
            relu.watchlist_groups.effective_active(true),
            DEFAULT_GROUP_ID
        );
    }

    /// Un groupe inconnu n'est jamais créé par la recopie ; le défaut, si.
    #[test]
    fn recopier_les_definitions_ne_cree_que_le_groupe_par_defaut() {
        let mut groupes = WatchlistGroupsConfig::default();
        assert!(!groupes.set_definitions("inconnu", &[]));
        assert!(groupes.groups.is_empty());
        assert!(groupes.set_definitions(DEFAULT_GROUP_ID, &[]));
        assert!(!groupes.set_definitions(DEFAULT_GROUP_ID, &[]));
        assert_eq!(groupes.groups.len(), 1);
    }

    /// Une config écrite avant la case multicompte a ses raccourcis F1/F2 désactivés, comme une
    /// installation neuve (décision du 2026-09-25).
    #[test]
    fn multicompte_desactive_par_defaut_meme_pour_une_config_ancienne() {
        let relu: OverlayConfig =
            toml::from_str("log_path = \"/config/wakfu.log\"").expect("relecture");
        assert!(!relu.multiaccount_shortcuts);
        assert!(!relu.shortcuts().multiaccount_enabled());
        assert!(!OverlayConfig::default().shortcuts().multiaccount_enabled());
    }

    /// La bande Récap déplacée (2026-09-17) : les deux coordonnées font l'aller-retour, elles
    /// s'écrivent AVANT `[shortcuts]` (sans quoi la table les avalerait, voir le champ
    /// `shortcuts`), et une config qui ne les porte pas — toutes celles écrites avant ce jour —
    /// se relit sans erreur, bande à son ancrage d'origine.
    #[test]
    fn aller_retour_de_la_position_du_recap() {
        let vierge = OverlayConfig::default();
        assert_eq!(vierge.recap_position(), None);

        let mut config = OverlayConfig {
            log_path: Some(PathBuf::from("/config/wakfu.log")),
            ..Default::default()
        };
        config.set_recap_position(Some((460, 234)));
        let raw = toml::to_string_pretty(&config).expect("sérialisation");
        let position = raw.find("recap_position_x").expect("clé écrite");
        let table = raw.find("[shortcuts]").expect("table écrite");
        assert!(
            position < table,
            "les clés de position doivent précéder `[shortcuts]`, sinon la table les avale :\n{raw}"
        );
        let relu: OverlayConfig = toml::from_str(&raw).expect("relecture");
        assert_eq!(relu.recap_position(), Some((460, 234)));

        let ancienne: OverlayConfig =
            toml::from_str("log_path = \"/config/wakfu.log\"").expect("ancienne config lisible");
        assert_eq!(ancienne.recap_position(), None);
    }

    /// Une seule des deux coordonnées ne fait pas une position — une bande collée contre un bord
    /// serait pire que l'ancrage d'origine, et faire échouer toute la lecture pire encore (le
    /// `log_path` partirait avec).
    #[test]
    fn une_demi_position_du_recap_ne_deplace_rien() {
        let bancale: OverlayConfig =
            toml::from_str("recap_position_x = 460").expect("config bancale lisible");
        assert_eq!(bancale.recap_position(), None);

        let mut config = OverlayConfig::default();
        config.set_recap_position(Some((460, 234)));
        config.set_recap_position(None);
        assert_eq!(config.recap_position_x, None);
        assert_eq!(config.recap_position_y, None);
    }

    /// La position du bouton œil fait l'aller-retour, avant `[shortcuts]` comme celle du Récap,
    /// et une config écrite avant elle se relit bouton à son ancrage d'origine.
    #[test]
    fn aller_retour_de_la_position_du_bouton_oeil() {
        let mut config = OverlayConfig {
            log_path: Some(PathBuf::from("/config/wakfu.log")),
            ..Default::default()
        };
        assert_eq!(config.click_through_position(), None);
        config.set_click_through_position(Some((640, 12)));
        let raw = toml::to_string_pretty(&config).expect("sérialisation");
        let position = raw.find("click_through_position_x").expect("clé écrite");
        let table = raw.find("[shortcuts]").expect("table écrite");
        assert!(position < table, "clés avalées par `[shortcuts]` :\n{raw}");
        let relu: OverlayConfig = toml::from_str(&raw).expect("relecture");
        assert_eq!(relu.click_through_position(), Some((640, 12)));

        let bancale: OverlayConfig =
            toml::from_str("click_through_position_y = 12").expect("config bancale lisible");
        assert_eq!(bancale.click_through_position(), None);

        config.set_click_through_position(None);
        assert_eq!(config.click_through_position_x, None);
        assert_eq!(config.click_through_position_y, None);
    }

    /// La position et l'orientation du bandeau Suivi font l'aller-retour, avant `[shortcuts]`,
    /// et une config écrite avant elles se relit bandeau horizontal, centré en haut du jeu.
    #[test]
    fn aller_retour_de_la_position_et_de_l_orientation_du_suivi() {
        let mut config = OverlayConfig {
            log_path: Some(PathBuf::from("/config/wakfu.log")),
            ..Default::default()
        };
        assert_eq!(config.watchlist_position(), None);
        assert!(!config.watchlist_vertical);
        config.set_watchlist_position(Some((12, 300)));
        config.watchlist_vertical = true;
        let raw = toml::to_string_pretty(&config).expect("sérialisation");
        let position = raw.find("watchlist_position_x").expect("clé écrite");
        let orientation = raw.find("watchlist_vertical").expect("clé écrite");
        let table = raw.find("[shortcuts]").expect("table écrite");
        assert!(
            position < table && orientation < table,
            "clés avalées :\n{raw}"
        );
        let relu: OverlayConfig = toml::from_str(&raw).expect("relecture");
        assert_eq!(relu.watchlist_position(), Some((12, 300)));
        assert!(relu.watchlist_vertical);

        let ancienne: OverlayConfig = toml::from_str("").expect("config vide lisible");
        assert_eq!(ancienne.watchlist_position(), None);
        assert!(!ancienne.watchlist_vertical);

        config.set_watchlist_position(None);
        assert_eq!(config.watchlist_position_x, None);
        assert_eq!(config.watchlist_position_y, None);
    }
}
