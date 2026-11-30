# `overlay-ui` — premier overlay réel (L2)

Fenêtres transparentes Windows (DirectComposition, voir spike S1) affichant deux zones réelles,
alimentées en direct par [`overlay-ingest`](../overlay-ingest/) + [`overlay-engine`](../overlay-engine/)
sur un vrai `wakfu.log` — voir [`docs/plan-architecture.md`](../../docs/plan-architecture.md) §6,
§9, §12.

## Prévisualisation à tout moment

**Windows** (binaire `wakfu-companion-overlay`) :

```
cd crates\overlay-ui
.\preview.ps1                          # découverte automatique du wakfu.log
.\preview.ps1 -LogPath <chemin>        # rejouer un fichier précis
.\preview.ps1 -Debug                   # build debug, plus rapide à itérer
```

**Linux / X11** (binaire `wakfu-companion-overlay-x11`, voir « Portage Linux » plus bas) — même
contrat, en bash, sans PowerShell :

```bash
bash crates/overlay-ui/preview.sh              # découverte automatique du wakfu.log
bash crates/overlay-ui/preview.sh <chemin>     # rejouer un fichier précis
bash crates/overlay-ui/preview.sh --debug      # build debug, plus rapide à itérer
```

Sur **SteamOS (Steam Deck)**, ni `cargo` ni compilateur ne sont installables durablement (rootfs en
lecture seule, réécrit à chaque mise à jour du système) : lancer **une fois**
`bash scripts/setup-steamdeck.sh`, qui crée un conteneur `distrobox` Arch partageant le HOME,
l'affichage, le GPU et l'audio de l'hôte, puis y installe les dépendances de compilation et
`rustup` (dans `~/.cargo`, donc conservé même si le conteneur est recréé). `preview.sh` **entre
tout seul** dans ce conteneur quand `cargo` manque sur l'hôte — la commande reste la même.

Les fenêtres overlay s'ancrent sur une fenêtre de jeu : elles n'apparaissent qu'avec **Wakfu
lancé** (mode Bureau ; XWayland suffit, `$DISPLAY` doit être défini). Le binaire Linux ne câble que
quatre des neuf actions à raccourci (voir « Raccourcis personnalisables » plus bas) : bascule,
quitter, Options, sélection multiple.

Prépare `vendor/wgpu-hal-30.0.1` (patch DirectComposition, à la racine du dépôt — voir
`patches/setup-vendor.sh`) s'il est absent, puis `cargo run -p overlay-ui`. `Ctrl+Shift+W` bascule
interactif / clic-traversant (hotkey global, fonctionne sans focus). `Ctrl+Shift+R` force un
rafraîchissement de tous les overlays (redessin + réaffirmation topmost immédiate — voir
`App::force_refresh`, `main.rs`) : demande utilisateur
explicite 2026-09-02 pour récupérer un overlay bloqué (mauvaise taille, plus au premier plan, Suivi
resté vide) sans relancer tout le processus.

Pour quitter : le bouton « Fermer l'overlay » en pied de l'onglet « Paramètres » de la fenêtre
Options (confirmé), l'entrée « Quitter » de la zone de notification — ou Ctrl+C dans le terminal.
Pas Échap : retour utilisateur 2026-09-02, contraint de faire un Ctrl+C dans le terminal
(` STATUS_CONTROL_C_EXIT` en sortie, normal dans ce cas mais ressemble à un plantage) car Échap ne
fonctionnait jamais malgré ce qu'annonçait la bannière — cause trouvée : les fenêtres overlay
portent `WS_EX_NOACTIVATE` (jamais désactivé, y compris en mode interactif, pour ne jamais voler le
focus au jeu) donc ne reçoivent JAMAIS `WindowEvent::KeyboardInput`. Un hotkey GLOBAL `Ctrl+Shift+Q`
(à l'origine en Ctrl+Alt, harmonisé sur Ctrl+Shift le 2026-09-06 comme `Ctrl+Shift+W`/
`Ctrl+Shift+R`) a réglé ça jusqu'au 2026-09-17, puis a été retiré à la demande de l'utilisateur :
une combinaison qui tue l'overlay d'un geste, sans confirmation, n'a pas sa place derrière un
raccourci global. `Ctrl+Alt+D` (déconnexion) a existé de même jusqu'au 2026-09-13 ; la
déconnexion elle-même a disparu le 2026-11-29 avec la connexion persistante.

## Raccourcis personnalisables (onglet « Raccourcis » de la fenêtre Options)

Toutes les combinaisons ci-dessus ne sont plus que des **valeurs par défaut** depuis le
2026-09-13 : l'onglet « Raccourcis » de la fenêtre Options (ouverte par le bouton « Options » du
bandeau de suivi, ou `Ctrl+Shift+O`) les change — clic sur une case, frappe de la nouvelle
combinaison, « Valider ». Voir `src/shortcuts.rs` (les huit actions, leurs défauts et le POURQUOI
de chacun, la lecture/écriture de la config, l'enregistrement auprès de l'OS),
`src/panels/raccourcis_tab.rs` (l'écran) et §9.1 quinquies du plan d'architecture pour les
décisions : modificateur obligatoire, doublons refusés, raccourcis suspendus tant que la fenêtre
est ouverte, échec d'enregistrement non fatal.

Persisté dans la table `[shortcuts]` du même `config.toml` que le chemin de `wakfu.log` ; un fichier
écrit par une version antérieure reste lisible tel quel. Le binaire Linux
(`src/bin/wakfu-companion-overlay-x11.rs`) n'enregistre que les actions de
`ShortcutAction::LINUX_SUPPORTED` (bascule, Options, sélection multiple du bandeau, invitation et
suivi de l'autre personnage) faute de câblage pour les autres — toutes restent éditables et
persistées.

## Deux fenêtres overlay indépendantes par personnage

Demande utilisateur explicite (2026-09-01) : Combat et Suivi ne sont plus deux panneaux dans une
même fenêtre, mais deux **fenêtres overlay réellement séparées** (`OverlayKind`, `main.rs`), toutes
deux ancrées sur la même fenêtre de jeu mais positionnées et redessinées indépendamment — pour
permettre à terme de piloter leur visibilité séparément (manuellement ou par un mécanisme
automatique, voir §9 du plan). Elles partagent le même type `OverlayWindow` (position/topmost/
redraw identiques pour les deux) : seul `kind` distingue la taille, l'ancrage et le contenu rendu.

- **Combat** (`src/panels/combat.rs`) — collée au bord GAUCHE de la fenêtre de jeu, centrée
  verticalement (comportement d'origine). Switch Alliés/Ennemis, liste verticale de portraits (de
  classe pour un allié classifié, **icône réelle du monstre** pour un ennemi résolu par le
  catalogue — 2026-09-02, repli générique sinon, voir plus bas), barre de dégâts par combattant,
  icône de connexion au compte. Pas de titre ni de fond opaque (retours utilisateur 2026-09-01) —
  voir la doc de tête du fichier pour le détail des refontes.
- **Suivi** (`src/panels/watchlist.rs`) — collée au bord HAUT de la fenêtre de jeu, centrée
  horizontalement, **largeur pilotée par le CONTENU** (`watchlist_target_width`, `main.rs` —
  recalculée à chaque redessin, jamais plus large que nécessaire pour les entrées actuellement
  affichées, plafonnée par une fraction de la largeur de la fenêtre de jeu réelle). Retour
  utilisateur 2026-09-02, deux allers-retours : 440px fixes étaient bien trop étroits ; une largeur
  fixe plus généreuse (fraction de la fenêtre de jeu) restait un problème dans l'autre sens — une
  fenêtre transparente plus large que son contenu réel reste cliquable/bloquante sur toute sa zone
  (pas de test de transparence par pixel côté Win32), l'utilisateur ne pouvait alors pas deviner où
  s'arrêtait l'overlay. Bande de tuiles carrées, **rendu refondu 2026-09-06 pour coller à
  l'apparence du JEU plutôt qu'à celle du dépôt web** : les tuiles OBJET (`overlay_engine::
  WakfuRarity`) sont désormais habillées de la vraie texture d'emplacement d'objet du jeu par
  rareté (`assets/items/Border-<RARETÉ>.webp`, `UiIcons::item_border` — voir
  `docs/design-system.md` §2.4/§7), les tuiles ENNEMI gardant un fond plat + bordure grise unie
  (pas de rareté, pas encore d'asset dédié) ; le compteur n'est plus une pilule qui déborde hors de
  la tuile mais un simple nombre incrusté dans son coin bas-droit, cerné de noir comme dans le jeu
  (`paint_count_inline`) — valeur courante d'un décompte en couleur kamas, cible en gris. Les deux
  boutons "+"/"−" sont désormais deux VRAIES icônes du jeu (`UiIcons::watchlist_add`/
  `watchlist_remove`) empilées verticalement (34px de large, gain de place) plutôt que deux tuiles
  dessinées à la main côte à côte — toujours INERTES (aucun formulaire d'ajout ni sélection
  multiple câblés côté overlay), infobulle à GAUCHE au survol (`show_tooltip_left`, seul endroit du
  panneau à ne pas suivre `combat::show_tooltip_above`). Puis une tuile par entrée suivie — icône
  réelle résolue par le catalogue, repli sur l'icône générique tant qu'elle n'est pas
  résolue/téléchargée ; nom complet en tooltip. Barre de défilement horizontale fine et flottante
  (`ScrollStyle::thin()`, retour utilisateur : le style natif large et gris « passe sur les
  objets », « pas très moderne ») plutôt que la barre native épaisse. Toujours en LECTURE SEULE
  côté définitions (la liste elle-même reste éditée sur le web) ; les compteurs, eux, sont
  incrémentés — et persistés localement — par l'overlay (voir `overlay_engine::watchlist`,
  `docs/plan-architecture.md` §14 point 3). N'apparaît pas tant que le compte ne déclare aucune
  entrée.

**Icônes réelles d'objets/monstres** (`remote_icons.rs`, lot L3 réduit — retour utilisateur
2026-09-02 : icône générique partout, tuiles impossibles à distinguer) : `spawn_catalog_thread`
charge le catalogue (offline-first — cache disque publié immédiatement, rafraîchi en arrière-plan
si `indexHash` a changé, voir `overlay-sync/README.md`) ; `RemoteIconStore`, un thread PARTAGÉ par
toutes les fenêtres, télécharge (repli disque, CDN communautaire `wakassets`) et décode chaque
icône une seule fois même avec plusieurs comptes ; `RemoteIconTextures`, PAR fenêtre, uploade les
octets décodés en texture `egui` (une `TextureHandle` n'est valide que pour SON `egui::Context`) —
utilisé aussi bien par le panneau Suivi que par le panneau Combat (icône de monstre par nom, aucun
id capturé au moment d'un combat contrairement à une entrée de suivi).

**Alertes de drop** (son + toast, §9 du plan) : les DEUX déclencheurs du web sont câblés,
`reason: 'countdown'` (décompte de suivi à 0, `overlay_engine::Engine::drain_watchlist_alerts`)
comme `reason: 'loot'` (ramassage d'un objet à son activé au compte,
`overlay_engine::Engine::drain_loot_alerts`, voir `overlay_engine::profile` — INDÉPENDANT de la
watchlist, lu depuis `data.profile.soundItems`). Dans les deux cas, `spawn_engine_thread` joue le
son correspondant (`alert_sound::{play_countdown_alert, play_loot_alert}`, `rodio`, fichiers mp3
identiques au web, sur un thread éphémère dédié — jamais bloquant pour l'ingestion du log) et
publie un toast (`panels::watchlist::WatchlistToast`, champ `reason: WatchlistToastReason`
pilotant le libellé) affiché sous la bande de tuiles pendant `TOAST_DURATION` (5 s), non
interactif. Réduit par rapport au web (`loot-alert.component.ts` : confettis, durée configurable) —
un seul emplacement de toast, le plus récent des deux déclencheurs écrase l'autre.

Voir §9 du plan pour le contenu complet visé. **Récap de session**
(kamas/XP/combats/butin) a été retiré (retour utilisateur 2026-09-01 : n'apportait plus rien une
fois le reste simplifié) — sera repensé dans un autre chantier, `overlay_engine::session::
SessionTotals` existe toujours côté moteur. **Disposition persistée par écran** : retirée (décision
du mainteneur, voir §9 du plan) — pas de repositionnement manuel des panneaux, l'ancrage automatique
(`App::anchor_position`) suffit. **Thème configurable** : décision du mainteneur (2026-09-02, voir
§9 du plan) — pas de thème ni de mode daltonien, un overlay colle au design du jeu plutôt que
d'offrir un réglage ; palette fixe assumée.

## Sans compte — récupération de l'historique (jusqu'en janvier 2027)

Depuis le 2026-11-29, l'overlay démarre sans compte et ne garde aucune session : la Carte
(`panels/login.rs`) ne couvre que le démarrage et la mise à jour, puis les fenêtres de l'overlay
s'ouvrent. Deux chemins seulement parlent encore au compte web, le temps de la période d'import :

1. **« Récupérer mon historique en ligne »** (Options › À propos › Vos données,
   `history_recovery.rs`) : appairage par code (`overlay_sync::pair_and_wait`, la page
   `<domaine>/pair?code=...` s'ouvre dans le navigateur), `GET /api/v1/auth/me`, recopie unique des
   réglages si `local-settings.json` manque (`GET /api/v1/settings`), import des quatre historiques
   dans `history.sqlite3`, `POST /api/v1/history/imported`, puis `DELETE /api/v1/auth/native/session`.
   Le jeton n'est jamais enregistré.
2. **Une session laissée par une version antérieure** (jeton dans le trousseau,
   `background::spawn_legacy_session_thread`) : au démarrage, en arrière-plan, la même suite
   (sans appairage), puis la session est effacée côté serveur et le jeton quitte le trousseau. Un
   échec garde le jeton et réessaie au lancement suivant ; rien ne bloque l'affichage. Seul
   l'ingestion de `wakfu.log` attend la recopie des réglages, au plus 20 s, et seulement si
   `local-settings.json` manque (`engine_thread::ACCOUNT_SETTINGS_WAIT`).

Le roster, le profil d'alertes et les recherches de chat vivent dans `local-settings.json`
(`overlay_engine::local_settings`). Plus rien n'est écrit au compte. Domaine de l'API configurable
via `WAKFU_COMPANION_API_URL` (utile contre un `wrangler pages dev` local du dépôt
`wakfu-companion`) ; repli par défaut sur la prod, `wakfu-companion.com`, pour tous les profils —
voir `overlay-sync/README.md`.

## Ancrage sur la fenêtre de jeu

L'overlay se cale automatiquement au bord gauche de la fenêtre du client Wakfu, verticalement
centré dessus (`GAME_EDGE_MARGIN_PX` dans `main.rs`, actuellement 12 px), et suit tout
déplacement/redimensionnement en continu — voir `src/game_window.rs` et §6.5 du plan pour le
détail (identification par suffixe de titre `" - WAKFU"`, le client étant Java donc son nom de
process n'est pas discriminant). Windows uniquement pour l'instant ; sur les autres OS
`GameWindowTracker::rect()` renvoie toujours `None` (l'overlay reste où winit le place par défaut),
en attendant l'équivalent X11 (S3, différé).

## Validation faite sur ce dépôt

Lancé contre le vrai `wakfu.log` de cette machine, capture d'écran à l'appui : le panneau affiche
de vrais combattants et de vrais nombres (dégâts, XP, kamas) — y compris des valeurs à neuf
chiffres (XP à ce niveau de personnage dans Wakfu, confirmé dans les lignes brutes du log avant de
conclure trop vite à un bug d'agrégation). Basculement clic-traversant confirmé fonctionnel
(`Ctrl+Shift+W`, logué dans les deux sens). Réutilise tel quel le fenêtrage validé par S1
(transparence, always-on-top, `WS_EX_NOACTIVATE`, clamp de redimensionnement) — pas retesté en
détail ici, voir `spikes/s1-window-windows/README.md` pour cette partie.

Ancrage sur la fenêtre de jeu validé contre le vrai client Wakfu (capture d'écran, overlay collé
au bord gauche et centré verticalement) puis en déplaçant la fenêtre de jeu par `SetWindowPos`
pendant qu'`overlay-ui` tournait : la position recalculée était correcte (`jeu.left + 12` en x,
centrage vertical en y) et appliquée en moins d'un tick (50 ms). Au passage, un bug latent trouvé
et corrigé — `render()` retournait tôt (frame `Occluded`/`Outdated`/`Timeout`) sans avoir traité
`textures_delta`, provoquant un panic d'epaint invisible en `--release` (`debug_assert!`) mais réel
en `cargo run` debug ; les deltas sont maintenant traités et vidés (`clear()`) avant toute sortie
anticipée.
