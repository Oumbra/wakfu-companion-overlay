//! Panneau "Suivi" (watchlist, §9 du plan) — bande horizontale de tuiles carrées, à l'image du
//! bandeau du dépôt web (`tracker-strip.component`/`.kpi`) : demande utilisateur explicite
//! 2026-09-01/02 (captures d'écran de référence à l'appui), qui remplace la première version en
//! liste verticale de lignes (retours utilisateur précédents, gardée en mémoire dans l'historique
//! Git mais plus dans ce fichier). Rendu dans sa PROPRE fenêtre overlay (`OverlayKind::Watchlist`,
//! `main.rs`), décorrélée de la fenêtre Combat — demande utilisateur explicite : les deux zones
//! doivent pouvoir, à terme, être pilotées indépendamment en visibilité.
//!
//! Les deux boutons "+"/"−" (voir `control_button`) reprennent l'intention du bandeau web
//! (ajouter un suivi / sélection multiple + suppression). Restés INERTES tant qu'aucun formulaire
//! d'ajout ni aucune sélection n'étaient câblés côté overlay (demande utilisateur d'alors : "je
//! pense qu'on le fera plus tard quand tu auras tout câblé"), **les deux sont branchés depuis le
//! 2026-09-13** :
//!
//! - "+" ouvre la modale Options sur l'onglet « Suivi » (`panels::suivi_tab`, voir
//!   [`WatchlistOutcome::open_watchlist`]), comme "Options" ouvre ce même écran sur l'onglet
//!   « Paramètres » ;
//! - "−" ouvre la **sélection multiple de la bande elle-même** ([`WatchlistSelection`]) : chaque
//!   tuile gagne une case à cocher en ton destructif, un bouton de suppression groupée apparaît
//!   sous la bande, et le retrait remonte à l'hôte ([`WatchlistOutcome::edit`]). `Ctrl+Shift+D`
//!   fait le même geste au clavier. Le panneau reste en LECTURE SEULE sur les entrées (voir
//!   `overlay_engine::watchlist` pour la frontière définitions/compteurs) : il demande, il
//!   n'applique pas.
//!
//! **Et les tuiles se réordonnent à la souris depuis le 2026-09-13** (demande utilisateur, dans la
//! foulée du même geste ajouté à l'onglet « Suivi ») : une tuile se prend et se repose ailleurs
//! dans la bande, curseur en croix fléchée, comme sur le site (`TrackerStripComponent`). La
//! mécanique est celle de [`crate::panels::tile_reorder`], partagée avec l'onglet — les deux
//! écrans réordonnent la même liste, ils ne peuvent pas le faire chacun à leur façon. Le panneau
//! reste en lecture seule ici aussi : l'ordre voulu remonte à l'hôte
//! ([`WatchlistOutcome::edit`]), qui seul écrit.
//!
//! Le retour qui a déclenché ce dernier branchement dit ce que dix jours d'inertie coûtent : « j'ai
//! beau appuyer sur le bouton moins, le mode de suppression multiple ne s'active pas [...] est-ce
//! qu'il y a un branchement qui n'a pas été fait ? ». L'infobulle promettait, la maquette montrait,
//! rien ne faisait — et aucun test ne demandait au bouton ce qu'il FAIT.
//!
//! Icône réelle de chaque tuile (retour utilisateur 2026-09-02 : « comme les images de
//! ressources/monstres n'est pas présent c'est très compliqué pour l'utilisateur » de distinguer
//! les tuiles entre elles) — résolue via `overlay_engine::CatalogIndex` (lot L3 réduit, voir
//! `catalog.rs`) puis téléchargée/décodée par `remote_icons::RemoteIconStore`, mise en cache par
//! fenêtre dans `remote_icons::RemoteIconTextures`. Repli sur l'icône générique (`UiIcons::
//! unknown_entity_texture`) tant que l'entrée n'est pas résolue par le catalogue OU que son icône
//! n'a pas fini de télécharger — jamais une tuile vide ou un blocage du rendu.
//!
//! **Refonte visuelle 2026-09-02** (retour utilisateur, capture d'écran du bandeau web à l'appui,
//! comparée au rendu overlay) — trois écarts corrigés pour rester RACCORD avec le web :
//! - Bordure/fond selon la RARETÉ de l'objet (`--rarity-color`, `styles.css` du dépôt web, voir
//!   `RARITY_COLORS`) plutôt qu'un simple bleu/orange objet/ennemi — miroir de `.kpi[class*=
//!   'rarity-']` (`tracker-strip.component.css`) : bordure pleine de la couleur de rareté, fond en
//!   dégradé diagonal de `mix(rarity 35%, panel-bg)` vers `panel-bg`. Un ennemi n'a pas de rareté
//!   (`.kpi.is-monster`) : bordure grise unie (`--text-muted`), fond plat, jamais de dégradé.
//! - Badge de compteur déplacé à L'EXTÉRIEUR du coin bas-droit (miroir de `.kpi-count-badge`,
//!   `bottom:-7px; right:-7px` — la tuile elle-même n'a plus AUCUN élément qui la recouvre),
//!   au lieu d'être peint PAR-DESSUS l'icône comme dans la version précédente.
//! - Couleurs du texte du badge : mode `up` en clair neutre, mode `down` avec la valeur COURANTE
//!   en couleur kamas (`--kama-color`, or) et la cible en gris (`--text-muted`) — miroir de
//!   `.kpi-count-badge.is-fraction`/`.kpi-count-badge-target`.
//!
//! **Refonte 2026-09-06** (retour utilisateur explicite, images de référence à l'appui) — cette
//! fois pour coller à l'apparence du JEU plutôt qu'à celle du dépôt web :
//! - Les deux tuiles "+"/"−" (bordure pointillée + glyphe ASCII dessinés à la main) sont
//!   remplacées par deux VRAIES icônes du jeu (`UiIcons::watchlist_add`/`watchlist_remove`, voir sa
//!   doc) empilées verticalement (+ au-dessus de −) plutôt que côte à côte — gain de place
//!   explicitement demandé (34px de large empilés contre 2×58px+écart côte à côte auparavant) ET
//!   réutilisation d'icônes que l'utilisateur reconnaît déjà dans l'interface du jeu, plutôt que
//!   des glyphes maison. Éclaircissement au survol précalculé (`ui_icons::brighten`, pas de tint
//!   dynamique, voir sa doc). Infobulle à GAUCHE désormais (`design::tooltip`, côté `Left`), pas au-dessus
//!   comme le reste du panneau — demande explicite pour CES deux boutons précisément.
//! - Les tuiles OBJET (`WatchlistKind::Item`) n'utilisent plus le dégradé diagonal dessiné à la
//!   main du point précédent : la texture `Border-<RARETÉ>.webp` correspondante (aujourd'hui
//!   `DsTexture::ItemBorder*`, résolue par `design::item_slot` ; voir `docs/design-system.md`
//!   §2.4/§7), exactement l'asset
//!   d'emplacement d'objet du jeu, sert de fond de la tuile — plus fidèle qu'une approximation de
//!   dégradé mesurée au pixel. Géométrie mesurée une fois par script Python/Pillow sur les 7
//!   fichiers (identique sur les 7) : fenêtre intérieure = pixels 52..460 d'un canevas 512×512,
//!   voir `ITEM_BORDER_INNER_MARGIN_RATIO`. Les tuiles ENNEMI (`WatchlistKind::Enemy`) gardent le
//!   style précédent (fond plat, bordure grise unie) — demande explicite : « pour les monstres, on
//!   verra ultérieurement comment on fait ».
//!
//! **Correctif same-day** (retour utilisateur, captures d'écran jeu/overlay à l'appui) : la
//! première version de ce point peignait la texture de bordure PAR-DESSUS l'icône. Or la fenêtre
//! intérieure de ces textures (52..460, ci-dessus) n'est PAS un trou transparent — un script
//! Python/Pillow sur les octets décodés le confirme : c'est un aplat semi-transparent (~70 %
//! d'opacité) teinté par la rareté (ex. `Border-LEGENDARY.webp` → `(139,149,0)`, un olive/jaune).
//! Peinte après l'icône, cette texture recouvrait donc l'icône ENTIÈRE d'un voile coloré — d'où le
//! rendu « en opacité » constaté (« j'ai l'impression que tu as mis les objets en opacité »),
//! flagrant sur les raretés à teinte franche (jaune/olive), plus discret sur une rareté déjà proche
//! en teinte de l'icône (ex. orangé). Le fond est maintenant peint EN PREMIER (comme un dégradé de
//! fond classique), l'icône ENSUITE par-dessus, opaque : elle recouvre l'essentiel de cet aplat, ne
//! laissant dépasser que l'anneau de rareté et un mince liseré — exactement le rendu du jeu. Icône
//! aussi agrandie (`ITEM_ICON_FILL_RATIO` 0.9 → 0.96, second retour du même message : « les objets
//! doivent être plus gros ») : rien n'empêche plus de s'approcher du bord de la fenêtre intérieure
//! maintenant que la bordure ne risque plus de la recouvrir.
//! - Le badge de compteur en pilule (débordant hors du coin bas-droit) est retiré : les captures de
//!   référence du jeu montrent un simple nombre en texte cerné de noir (même procédé que
//!   `design::text::paint_outlined_text`, réutilisé ici), incrusté DANS le coin bas-droit de la tuile —
//!   voir `paint_count_inline`. Plus aucun débordement hors tuile : `content_width` n'a donc plus
//!   besoin de réserver `BADGE_OVERFLOW` (retiré).
//!
//! **Refonte 2026-09-06 (design system boutons icône)** — retour utilisateur explicite (image de
//! référence à l'appui, `menu-button-icon-first-plan.png`), les boutons "+"/"−" doivent maintenant
//! utiliser EXACTEMENT le même système que les boutons Combat (lien externe, Options) : voir doc de
//! `ui_icons` et `panels::icon_button`. Deux changements :
//! - Les icônes "+"/"−" déjà intégrées à un fond (`watchlist-add.png`/`watchlist-remove.png`, retour
//!   précédent ci-dessus) sont remplacées par des glyphes SEULS à fond transparent
//!   (`UiIcons::icon_plus`/`icon_minus`), composés avec le MÊME socle `button_background`/
//!   `button_background_hover` que Combat (`control_button`, désormais un fin appel à
//!   `icon_button::paint_icon_button`) — plus une variante "survolée" approximée par éclaircissement
//!   (`brighten`, retiré), mais la même paire de teintes exactes `#c5cbcc`/`#f4d89f` partout.
//! - Empilement VERTICAL conservé (`control_button_row`) — une première passe l'avait remplacé par
//!   une disposition horizontale (mauvaise lecture de « pas en vertical mais toujours en horizontal
//!   [comme Combat] », qui décrivait Combat, pas une consigne pour le Suivi), corrigée dans l'heure
//!   suivante sur retour utilisateur explicite, capture d'écran de l'artefact à l'appui : « le
//!   bouton plus et moins qui doivent être verticaux et pas horizontaux comme les autres boutons
//!   external link et options ». Fond translucide ajouté derrière la paire (`icon_button::
//!   PANEL_BACKDROP_FILL`), avec une marge symétrique sur les quatre côtés (`CONTROL_BUTTON_GAP`,
//!   réutilisée aussi comme marge — même convention que `combat::ICON_BUTTON_GAP`), mais SANS
//!   changer l'orientation : Combat et Suivi partagent le même socle et la même teinte d'icône,
//!   PAS la même disposition. `content_width` recalcule `control_row_width` en conséquence (un seul
//!   bouton de large, pas deux). L'infobulle reste à GAUCHE (`design::tooltip`, côté `Left`) : la réserve
//!   `CONTROL_TOOLTIP_RESERVE` protège les deux boutons, empilés à la MÊME abscisse.
//!
//! **Refonte 2026-09-08 (déplacement Détails/Options depuis Combat)** — demande utilisateur
//! explicite : le panneau Combat n'est pas toujours affiché (aucun combat en cours), contrairement
//! au panneau Suivi qui reste visible en permanence ; les boutons "Détails"/"lien externe" et
//! "Options" (jusque-là dans `combat::bottom_toolbar`, retirée) rejoignent donc ce bandeau, dans le
//! carré 2×2 que devient `control_button_row` :
//! ```text
//! [+] [−]
//! [🔗] [⚙]
//! ```
//! "+" garde sa place (coin haut-gauche), "−" vient à sa DROITE (au lieu d'en dessous), "Détails"
//! (lien externe) sous le "+", "Options" (l'écrou) sous le "−" — disposition donnée explicitement
//! par l'utilisateur (Options/Détails initialement intervertis par erreur, corrigé dans l'heure sur
//! nouvelle demande explicite). "Options"/"Détails" restent CLIQUABLES (`Sense::click()`)
//! exactement comme dans `combat::bottom_toolbar` avant leur déplacement ; "+" et "−" le
//! deviennent à leur tour le 2026-09-13 (voir plus bas, [`control_button_row`]) — **aucun des
//! quatre n'est plus inerte**.
//!
//! **Infobulle par COLONNE, pas par bouton** (retour utilisateur explicite : « la souris doit
//! pouvoir passer d'un bouton à l'autre sans qu'il y ait un problème au niveau de la tooltip » — un
//! bouton de droite affichant son infobulle à GAUCHE la ferait apparaître PAR-DESSUS son voisin de
//! gauche, gênant le survol de ce dernier) : la colonne de GAUCHE ("+"/"Détails") affiche son
//! infobulle à GAUCHE (`design::tooltip`, côté `Left`), la colonne de DROITE ("−"/"Options") l'affiche à
//! DROITE (côté `Right`) — voir
//! `control_button`, dont le côté d'infobulle dépend maintenant de la COLONNE (paramètre
//! `TooltipSide`), pas du rôle inerte/cliquable du bouton. `CONTROL_TOOLTIP_RESERVE` (mesurée sur
//! "Supprimer (Ctrl+Shift+D)", le plus long des quatre libellés — désormais sur la colonne DROITE)
//! est réutilisée SYMÉTRIQUEMENT des deux côtés du carré (voir `content_width`) : plus un seul
//! côté à réserver, il en faut désormais un de chaque, sans quoi l'infobulle du bouton de droite
//! (« Supprimer »/« Options ») n'aurait pas la place de s'afficher entièrement à droite.
//!
//! Ce carré est maintenant peint INCONDITIONNELLEMENT (voir `show`, le garde `if !entries.
//! is_empty()` qui masquait TOUT le bandeau, boutons compris, est retiré) — sans quoi Options/
//! Détails resteraient inatteignables tant qu'aucun objet n'est suivi, ce que la fenêtre elle-même
//! ne laissait déjà plus deviner : `content_width(0)` réservait DÉJÀ la largeur du carré de
//! contrôle avant ce changement (voir sa doc), seul `show` ne peignait rien dans cet espace.
//!
//! **Règle supplémentaire** (demande utilisateur explicite) : le bouton "−" est visuellement
//! DÉSACTIVÉ tant qu'aucune entrée n'est suivie — rien à supprimer dans ce cas — et reste ENFONCÉ
//! tant que la sélection est ouverte, comme un onglet actif (voir `ControlButtonState`). "+"/"Options"/"Détails" restent toujours activés (aucune des trois
//! actions ne dépend du contenu de la watchlist).
//!
//! **Migration 2026-09-10 (décision utilisateur, captures à l'appui)** : les quatre boutons du
//! carré de contrôle passent de `panels::icon_button::paint_icon_button` — qui prenait quatre
//! `egui::TextureHandle` en paramètres, à charge de l'appelant de les câbler — au composant
//! `design::icon_button`, qui résout ses textures par le manifeste. Ce panneau ne connaît plus
//! aucune texture de bouton, seulement quatre `DsTexture`. Détail des écarts de rendu et de ce qui
//! reste à la charge du panneau (le placement des infobulles) dans la doc de `control_button` ;
//! avant/après dans `overlay-testkit/tests/icon_button_migration.rs`.
//!
//! **Refonte 2026-09-13 (bandeau vide : rangée 1×4, infobulles en dessous)** — retour utilisateur
//! explicite, deux captures à l'appui : tant qu'aucun suivi n'est renseigné, le carré 2×2 n'a que
//! ses infobulles pour voisins, et celles-ci « rendent la lecture et l'usage très pénibles ».
//! Cause : `CONTROL_TOOLTIP_RESERVE` (88 px) a été mesurée sur « Supprimer » AVANT que les
//! libellés n'annoncent leur raccourci (« Ajouter (Ctrl+Shift+A) », ~130 px) ; aucun des replis
//! latéraux de `design::tooltip` ne tient plus, et l'infobulle retombe PAR-DESSUS les autres
//! boutons du carré. Décision : sans entrée, les quatre boutons s'alignent en UNE rangée, dans
//! l'ordre « Ajouter », « Supprimer », « Détails », « Options », et leur infobulle s'ouvre EN
//! DESSOUS (`design::TooltipSide::Below`) — sous une rangée, aucun bouton n'est jamais recouvert,
//! et la fenêtre Suivi a toujours de la place en bas (`main.rs::WATCHLIST_HEIGHT`, dimensionnée
//! pour loger un toast). Voir [`ControlLayout`] : le carré 2×2 reste la disposition dès qu'une
//! entrée existe.
//!
//! **Refonte 2026-09-13, même jour (carré 2×2 : infobulles par LIGNE, dessus/dessous)** — suite
//! du même retour : « pour les deux boutons du bas, afficher [les infobulles] en dessous, comme
//! pour les objets suivis ; pour les boutons du dessus, Ajouter et Supprimer, au-dessus ». Le côté
//! venait de la position dans la grille, par LIGNE : « + »/« − » au-dessus, « Détails »/
//! « Options » en dessous. La place au-dessus venait de `render_content::WATCHLIST_TOP_MARGIN`,
//! qui décalait la bande vers le bas d'autant. **Cette moitié-là n'a pas tenu la journée** — voir
//! ci-dessous.
//!
//! **Refonte 2026-09-13, le soir (tout en dessous, la bande remonte)** — retour utilisateur, deux
//! captures à l'appui, dont un bandeau sans aucun suivi : « que la bande de suivi ne soit pas
//! autant décalée par rapport au haut de la fenêtre du jeu, c'est très dérangeant visuellement,
//! et encore plus lorsqu'il n'y a pas du tout de suivi — il y a quatre boutons qui flottent dans
//! le vide, c'est très perturbant ». Le remède est venu avec la demande : « intervertir les
//! choses [...] le tooltip d'Ajouter se comporterait comme celui de Détails, il s'afficherait en
//! bas du bouton ; pareil pour Options et Supprimer [...] en collant la bande plus haut et en
//! laissant juste l'espace nécessaire — on gagnerait la moitié, peut-être plus, du vide ».
//!
//! Les quatre infobulles du carré s'ouvrent donc EN DESSOUS (`design::TooltipSide::Below`), et
//! celles des tuiles aussi. Deux précautions, sans quoi l'interversion rendrait le bandeau
//! inutilisable — un côté « libre » ne l'est que pour le bouton du bas :
//!
//! - les quatre infobulles du carré s'accrochent au CARRÉ entier (`design::Tooltip::anchor`, voir
//!   `control_button_row`), pas à leur bouton : « en dessous de + », c'est « par-dessus Détails »,
//!   exactement le recouvrement que le retour du 2026-09-08 avait fait corriger ;
//! - celle d'une tuile s'accroche à la bande jusqu'au bas de sa zone défilante (voir
//!   [`paint_tile_tips`]), barre de défilement comprise : ouverte sous la seule tuile, elle
//!   masquerait la barre qu'on vient de mettre là.
//!
//! `render_content::WATCHLIST_TOP_MARGIN` disparaît au profit de
//! `render_content::WATCHLIST_TOOLTIP_RESERVE` : même valeur, mais elle laisse de la hauteur de
//! fenêtre SOUS la bande au lieu d'en pousser le contenu vers le bas. La bande touche le bord haut
//! de sa fenêtre ; ce qui l'éloigne encore du client (28 px) n'est plus que l'ancrage de la
//! fenêtre elle-même (`main.rs::GAME_TOP_MARGIN_PX`). `CONTROL_TOOLTIP_RESERVE` est remesurée une
//! dernière fois (voir sa doc) : plus rien à gauche, 88 px à droite.
//!
//! **Refonte 2026-09-15 (Suivi coupé : rangée 1×2)** — retour utilisateur explicite : « lorsque le
//! suivi est désactivé, il faut retirer les boutons "+" et "-" du bandeau ». La case « Activer le
//! Suivi » décochée (`panels::feature_switch`), l'hôte vidait déjà le bandeau de ses tuiles sans
//! toucher au carré de contrôle — « + » restait offert alors qu'il n'y a plus rien à suivre, et
//! « − » n'était que grisé faute de liste. Les deux boutons ne sont désormais plus peints du tout
//! ([`ControlLayout::RowTrackingOff`]) et la rangée se referme sur les deux qui gardent un sens :
//! ```text
//! [🔗] [⚙]
//! ```
//! « Options » reste le seul accès à la fenêtre de réglages depuis le jeu, donc le seul moyen de
//! RÉACTIVER le Suivi : le retirer lui aussi enfermerait dehors qui vient de décocher la case (même
//! raisonnement que la refonte 2026-09-08, qui avait rendu le carré inconditionnel). La fenêtre
//! rétrécit d'autant (`content_width`, deux boutons de moins) plutôt que de garder la place d'une
//! rangée à demi vide — une fenêtre plus large que son contenu reste cliquable sur toute sa zone,
//! le défaut que le dimensionnement dynamique corrige depuis le 2026-09-02. Le décompte d'entrées
//! ne suffit pas à distinguer les deux cas : un bandeau vide Suivi ACTIF garde bien ses quatre
//! boutons, d'où le `tracking_enabled` qui descend jusqu'ici depuis
//! `render_content::RenderContent`. Capture de non-régression :
//! `overlay-testkit/tests/panels.rs::panneau_suivi_coupe_sans_boutons_plus_et_moins`.
//!
//! ## Une poignée pour le déplacer, une icône pour le coucher (2026-09-28)
//!
//! Demande utilisateur : « sur l'overlay de suivi, quand l'utilisateur passe sa souris dessus,
//! une petite poignée [...] la croix de drag and drop [...] qu'il puisse déplacer le suivi
//! n'importe où sur l'écran et que ce soit enregistré, comme le récap », puis « lui permettre de
//! changer l'orientation [...] s'il veut le coller sur un des deux côtés, qu'il puisse le mettre
//! de manière verticale », et « un petit icône pour reset le déplacement [...] avec la confirm
//! box, comme pour l'overlay de combat ».
//!
//! D'où une **pastille à trois glyphes** ([`chrome_pill`]), toujours au même endroit — la colonne
//! de gauche du bandeau horizontal, la rangée du haut du bandeau vertical — et **seulement au
//! survol**, comme celles du Récap et du Combat : l'icône d'orientation en tête, la poignée
//! (curseur en croix fléchée) au milieu, et le replacement en dernier, **une fois le bandeau
//! déplacé** seulement. La place de la pastille est gardée en permanence ([`CHROME_RESERVE`]) :
//! une fenêtre qui s'élargirait au survol déplacerait le bandeau sous la souris.
//!
//! Le panneau ne bouge rien lui-même : le geste, la bascule et la demande de replacement
//! remontent à l'hôte ([`WatchlistOutcome::drag`], [`WatchlistOutcome::toggle_orientation`],
//! [`WatchlistOutcome::restore_requested`]), qui pose la fenêtre (`watchlist_placement`), écrit
//! la config et ouvre la confirmation (`ResetTarget::WatchlistPosition`).
//!
//! **Vertical**, le carré de contrôle reste en tête et les tuiles s'empilent dessous, dans une
//! zone qui défile de haut en bas. Les infobulles et le toast s'ouvrent alors sur le CÔTÉ, vers
//! le centre du jeu ([`WatchlistChrome::side`]) — dans une réserve que l'hôte n'ajoute à la
//! fenêtre que le temps du survol ou du toast (`watchlist_placement::Expansion`).

use overlay_engine::{CatalogIndex, WatchlistEntry, WatchlistKind, WatchlistMode};

use crate::design::{self, text, DsIcon, IconContext};
use crate::rarity_bridge::to_slot_rarity;
use crate::remote_icons::{RemoteIconStore, RemoteIconTextures};
use crate::shortcuts::{ShortcutAction, ShortcutBindings};
use crate::ui_icons::UiIcons;

/// Durée d'affichage du toast d'alerte avant fermeture automatique, **quand le compte n'en a pas
/// réglé d'autre** (§9 du plan : « toast ≤ 5 s, non bloquant »).
///
/// Ce n'est plus la seule valeur possible depuis le 2026-09-12 : l'onglet « Alertes » de la
/// fenêtre Options règle la durée (`AlertProfile::duration_seconds`, 0,5 à 30 s) et la fermeture
/// manuelle. Elle reste le repli tant qu'aucun profil n'est descendu du compte.
///
/// Un toast peut de toute façon être fermé PLUS TÔT par un clic (voir `toast_card`) : les deux
/// cohabitent, contrairement au réglage exclusif `ProfileService.alertManualClose` côté web, où
/// « manuelle » retire la minuterie ET « automatique » retire la croix.
pub const TOAST_DURATION: std::time::Duration = std::time::Duration::from_secs(5);

/// Distingue les déclencheurs de toast possibles (miroir de `LootAlertEvent.reason`,
/// `loot-alert.service.ts`) — seul le libellé affiché change (voir `toast_card`), le son a déjà
/// été choisi par l'appelant (`main.rs::spawn_engine_thread`, `alert_sound::{play_countdown_alert,
/// play_loot_alert}`) avant même la construction de ce toast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchlistToastReason {
    /// Un décompte de suivi (mode `down`) vient d'atteindre 0.
    Countdown,
    /// Un objectif de suivi (mode `goal`, 2026-09-17) vient d'atteindre sa cible — même son que
    /// le décompte (`alert_sound::play_countdown_alert`), seul le titre de la carte change.
    Goal,
    /// Un objet à son activé (compte, voir `overlay_engine::profile`) vient d'être ramassé —
    /// `quantity` affichée seulement si > 1 (voir `toast_card`).
    Loot { quantity: i64 },
    /// Un message de chat correspond à une recherche de l'onglet « Chat » (2026-09-13, voir
    /// `overlay_engine::chat_alert`). **Pas d'icône, pas de confettis** : ce n'est pas une
    /// célébration, c'est un message à lire — et un clic sur la carte prépare la réponse en privé
    /// (voir `toast_card` et `WatchlistOutcome::whisper_to`).
    Chat {
        /// Le canal du message — son libellé et sa couleur (celle du client,
        /// `tokens::chat_channel_color`) font la seconde moitié du titre.
        channel: overlay_engine::ChatChannel,
        /// Le mot de la recherche qui a correspondu, pour le titre.
        word: String,
        author: String,
        message: String,
    },
}

/// Un confetti du toast — mêmes bornes aléatoires que `buildConfetti()`
/// (`loot-alert.component.ts`) : position/délai/durée/rotation/couleur tirés UNE FOIS à la
/// création du toast (voir `build_confetti`, appelé par `main.rs::spawn_engine_thread`) puis
/// rejoués en boucle tant que le toast reste affiché — miroir de l'animation CSS `confetti-fall`
/// (`animation-iteration-count: infinite`), ici recalculée à chaque frame depuis
/// `WatchlistToast::created_at` puisque `egui` n'a pas de moteur d'animation CSS (voir `toast_card`).
#[derive(Debug, Clone, Copy)]
pub struct ConfettiPiece {
    /// Position horizontale, en fraction (0.0-1.0) de `TOAST_LAYER_WIDTH` — miroir de `left`
    /// (`Math.random() * 100`, en %).
    left_frac: f32,
    /// Retard avant le début de la chute, en secondes — miroir de `delay` (0.0-0.3s).
    delay: f32,
    /// Durée d'une chute complète, en secondes — miroir de `duration` (1.1-1.9s).
    duration: f32,
    /// Rotation totale atteinte en fin de chute, en radians — miroir de `rotate` (0-360deg,
    /// `--rot` en CSS).
    rotation: f32,
    color: egui::Color32,
}

/// Mêmes 8 couleurs que `CONFETTI_COLORS` (`loot-alert.component.ts`), reprises telles quelles.
const CONFETTI_COLORS: [egui::Color32; 8] = [
    egui::Color32::from_rgb(0xff, 0xb7, 0x03),
    egui::Color32::from_rgb(0xfb, 0x85, 0x00),
    egui::Color32::from_rgb(0x21, 0x9e, 0xbc),
    egui::Color32::from_rgb(0x8e, 0xca, 0xe6),
    egui::Color32::from_rgb(0xff, 0x00, 0x6e),
    egui::Color32::from_rgb(0x83, 0x38, 0xec),
    egui::Color32::from_rgb(0x3a, 0x86, 0xff),
    egui::Color32::from_rgb(0x06, 0xd6, 0xa0),
];
/// Même effectif que `CONFETTI_PIECE_COUNT` (`loot-alert.component.ts`).
const CONFETTI_PIECE_COUNT: usize = 28;

/// Générateur pseudo-aléatoire minimal (xorshift64) — pas de dépendance `rand` pour la seule
/// dispersion visuelle des confettis (aucun besoin cryptographique ni même de reproductibilité).
struct SmallRng(u64);

impl SmallRng {
    /// Graine dérivée de l'horloge système à chaque appel de `build_confetti`, pour que deux
    /// toasts consécutifs n'affichent pas exactement la même dispersion.
    fn seeded() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9e37_79b9_7f4a_7c15);
        Self(nanos | 1) // jamais 0 : état absorbant du xorshift
    }

    /// Suivant, dans `[0.0, 1.0)`.
    fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u32 << 24) as f32
    }
}

/// Construit un jeu de confettis aléatoire — miroir de `buildConfetti()`
/// (`loot-alert.component.ts`), appelé une fois par déclenchement de toast (voir
/// `main.rs::spawn_engine_thread`) pour que la dispersion reste stable tant que le toast est
/// affiché, plutôt que régénérée à chaque frame.
pub fn build_confetti() -> Vec<ConfettiPiece> {
    let mut rng = SmallRng::seeded();
    (0..CONFETTI_PIECE_COUNT)
        .map(|_| ConfettiPiece {
            left_frac: rng.next_f32(),
            delay: rng.next_f32() * 0.3,
            duration: 1.1 + rng.next_f32() * 0.8,
            rotation: rng.next_f32() * std::f32::consts::TAU,
            color: CONFETTI_COLORS
                [(rng.next_f32() * CONFETTI_COLORS.len() as f32) as usize % CONFETTI_COLORS.len()],
        })
        .collect()
}

/// Un décompte de suivi à 0, un objectif atteint OU un ramassage à son activé (voir
/// `WatchlistToastReason`) — construit
/// par `main.rs::spawn_engine_thread` à réception de l'alerte, publié via `ArcSwap` (comme
/// `watchlist`/`snapshot`) pour que le thread UI l'affiche sans coupler le thread Engine au rendu.
#[derive(Debug, Clone)]
pub struct WatchlistToast {
    pub name: String,
    pub kind: WatchlistKind,
    pub reason: WatchlistToastReason,
    /// Id catalogue de l'objet/monstre, quand connu — résolution non ambiguë de l'icône affichée
    /// (voir `toast_card`), même principe que `WatchlistEntry::catalog_id`.
    pub catalog_id: Option<i64>,
    /// Instant de création — sert de référence de temps à l'animation d'entrée et à la boucle de
    /// confettis (voir `toast_card`), indépendamment de `hide_at`.
    pub created_at: std::time::Instant,
    /// Dispersion tirée une fois à la création (voir `build_confetti`) — stable tant que le toast
    /// reste affiché.
    pub confetti: Vec<ConfettiPiece>,
    /// Instant auquel le toast doit cesser de s'afficher — comparé à l'instant courant (`now`,
    /// fourni par l'appelant, voir `show`/`is_active`) à chaque rendu plutôt que de faire expirer
    /// activement l'`ArcSwap` : cette architecture n'a pas de boucle de rendu continue (§6.1 du
    /// plan), `main.rs::render`
    /// reprogramme lui-même un redessin à cette échéance via `OverlayWindow::next_redraw_at` pour
    /// que le toast disparaisse sans qu'aucun autre événement n'ait à se produire. Peut aussi être
    /// effacé PLUS TÔT par un clic (voir `toast_card`, `main.rs::window_event`).
    ///
    /// **`None` = « ne se ferme qu'à la main »** (`alertManualClose` du profil, réglable depuis
    /// l'onglet « Alertes » depuis le 2026-09-12). Un `Option` plutôt qu'une échéance posée très
    /// loin : le toast est peint PAR-DESSUS LE JEU, et une durée de vingt-quatre heures écrite
    /// pour dire « jamais » finit toujours par être lue comme une durée.
    pub hide_at: Option<std::time::Instant>,
}

/// Vrai tant que `toast` n'a pas atteint son expiration — source de vérité unique utilisée à la
/// fois ici (`show`) et par `main.rs` (gabarit dynamique de la fenêtre Suivi, garde d'affichage
/// quand la watchlist elle-même est vide) sur « un toast est-il actuellement affiché ? ».
///
/// `now` est fourni par l'appelant plutôt que lu ici (horloge injectable, §17.1 du plan) : lire
/// `Instant::now()` à l'intérieur de cette fonction rendrait le résultat dépendant de l'instant
/// réel d'exécution, donc non reproductible pour un futur harnais de rendu offscreen qui fige
/// `now` — un même `WatchlistToast` doit produire le même résultat quel que soit le moment où le
/// test tourne. `main.rs` calcule `now` UNE FOIS par frame (`window_event`) et le fait transiter
/// jusqu'ici comme jusqu'à `toast_card`, pour qu'un même rendu utilise une seule référence de
/// temps cohérente.
pub fn is_active(toast: Option<&WatchlistToast>, now: std::time::Instant) -> bool {
    toast.is_some_and(|t| t.hide_at.is_none_or(|hide_at| hide_at > now))
}

/// Côté d'une tuile — **celui du composant**, pas une valeur propre au panneau.
///
/// Ce fut `58.0` en dur (la cote de `.kpi`, `tracker-strip.component.css`) jusqu'au 2026-09-12,
/// même valeur que `tokens::ITEM_SLOT_SIZE` mais écrite deux fois : le passage du composant aux
/// cotes du client (64 px) aurait laissé le bandeau à 58 sans que rien ne le signale. La largeur
/// de la fenêtre se calcule ici (voir `panel_width`), la taille d'un emplacement non.
const TILE_SIZE: f32 = design::tokens::ITEM_SLOT_SIZE;
/// Un peu plus que le simple espacement visuel du web (`.kpi-strip { gap: ... }`) — écart
/// suffisant pour distinguer clairement deux tuiles adjacentes.
///
/// **Reste à 12 px** alors que le client serre ses cases à 2 (`item_slot_gap`) : c'est la densité
/// d'une grille d'inventaire, pas celle d'un bandeau de suivi posé par-dessus le jeu, et cette
/// valeur-ci vient d'un réglage utilisateur.
const TILE_GAP: f32 = 12.0;
/// `app-item-icon [size]="30"` dans le template web. Ne sert plus à la tuile — `design::item_slot`
/// porte désormais cette cote sous le nom `ITEM_SLOT_PLAIN_ICON_FILL`, en fraction du côté plutôt
/// qu'en pixels — mais reste la taille des icônes du bandeau hors tuile.
const ICON_SIZE: f32 = 30.0;

/// Fond translucide peint sous le carré de contrôle, AVANT ses boutons.
///
/// La planche de référence fournie par l'utilisateur (2026-09-06) montre un léger fond noir
/// semi-opaque derrière la bande de boutons de premier plan du jeu, visible dans le petit écart
/// entre deux boutons adjacents et sur les bords. Même teinte que la ligne leader du panneau
/// Combat, un bandeau translucide déjà validé ailleurs dans cette interface — pas une nouvelle
/// valeur d'opacité inventée pour l'occasion. Les deux copies ont été réunies dans
/// `tokens::OVERLAY_BACKDROP` le 2026-09-12.
///
/// Vivait dans `panels::icon_button` jusqu'au 2026-09-10, du temps où `combat::bottom_toolbar` en
/// avait besoin elle aussi ; ce carré en est le seul utilisateur depuis que les quatre boutons y
/// ont été regroupés.
use crate::design::tokens::OVERLAY_BACKDROP as PANEL_BACKDROP_FILL;
/// Rayon d'angle du fond translucide — voir [`PANEL_BACKDROP_FILL`].
const PANEL_BACKDROP_ROUNDING: f32 = 6.0;

/// Taille (largeur ET hauteur) du socle des 4 boutons du carré de contrôle
/// (`DsTexture::ButtonIconFirstPlan`, voir doc de module, migration 2026-09-10) — mise à l'échelle
/// du socle NATIF (`design::tokens::ICON_BUTTON_SIZE`, 36×36), pas une taille fixe indépendante. Ramenée
/// de 34×34 (taille déjà validée par l'utilisateur avant le passage au design system commun) à
/// 24×24 — à l'essai, retour utilisateur explicite 2026-09-06 (« essaie vingt-quatre sur
/// vingt-quatre pour voir le rendu que ça fait »).
///
/// **26×26 depuis le 2026-09-13**, et ce n'est pas un réglage d'apparence : c'est la taille qui
/// fait du carré de contrôle un carré de la taille d'une CASE du jeu. `control_row_height` vaut
/// `4 × 3 + 26 × 2` = 64, soit exactement [`TILE_SIZE`] — hauts alignés, bas alignés, la trame
/// d'une grille d'inventaire au lieu d'un bloc de 60 px qui flotte dans 64. Demande utilisateur,
/// deuxième des deux propositions qu'elle formulait : « soit qu'il soit aligné au milieu de
/// manière verticale, soit qu'on augmente la taille des quatre boutons pour que le carré, avec le
/// fond de section en plus, fasse la hauteur d'un item slot » — les deux ont été rendues à
/// l'échelle (`overlay-testkit/examples/bandeau-carre-hauteur.rs`), celle-ci a été retenue.
///
/// Le centrage de l'autre proposition reste en place et devient neutre de lui-même : à cette
/// taille, il n'y a plus d'écart à combler (voir [`control_row_centering`]).
const CONTROL_BUTTON_SIZE: f32 = 26.0;
/// Écart entre deux boutons adjacents du carré de contrôle (voir doc de module, refonte
/// 2026-09-06 — 1×2 boutons empilés à l'origine, 2×2 depuis la refonte 2026-09-08), réutilisé
/// aussi comme marge du fond translucide sur les quatre côtés — volontairement plus serré que
/// `TILE_GAP` (les boutons du carré forment un seul groupe visuel, pas des entrées indépendantes).
const CONTROL_BUTTON_GAP: f32 = 4.0;
/// Espace réservé de CHAQUE CÔTÉ du carré de contrôle, pour que l'infobulle des boutons de sa
/// colonne de GAUCHE (`design::tooltip`, côté `Left`) et de sa colonne de DROITE (côté `Right`) aient
/// matériellement la place de s'afficher entièrement — retour utilisateur 2026-09-06, capture
/// d'écran à l'appui : sans la réserve GAUCHE, l'infobulle de "+" s'affichait à DROITE (chevauchant
/// la première tuile) malgré `RectAlign::LEFT` demandé, car la fenêtre Suivi est dimensionnée pile
/// sur son contenu (`content_width`) — la colonne de contrôle est le tout premier élément, collé au
/// bord gauche de la fenêtre à quelques pixels de marge près (`WATCHLIST_INNER_MARGIN`, `main.rs`) :
/// `RectAlign::find_best_align` (voir sa doc, `design::tooltip`) rejette alors
/// LEFT/LEFT_START/LEFT_END, aucun n'y tenant, et retombe sur RIGHT — PHYSIQUEMENT, une popup ne
/// peut pas se peindre en dehors de la fenêtre qui la contient (contrairement à `combat::
/// `design::tooltip`, où le problème ne concernait qu'un AXE d'alignement, ici il n'existe aucun
/// repli qui n'exige pas de place à gauche).
///
/// Valeur mesurée (pas devinée) : rendu offscreen du bouton survolé sur un canevas large (sans
/// contrainte de bord), diff pixel par pixel avec le même rendu non survolé — l'infobulle
/// "Supprimer" (le plus long des quatre libellés du carré) occupe alors ~74px de large avec ~4px
/// d'écart depuis le bord du bouton, soit ~78px de pied total ; arrondi à 88px pour absorber marge
/// d'erreur de mesure/anticrénelage.
///
/// **Refonte 2026-09-08** : réutilisée SYMÉTRIQUEMENT à DROITE du carré depuis que la colonne de
/// droite ("−"/"Options") affiche elle aussi son infobulle à droite (côté `Right`, voir
/// doc de module) — sans cette réserve miroir, le même problème de place se reproduirait côté
/// droit dès que la watchlist est vide ou n'a que peu d'entrées (`content_width` n'aurait alors
/// presque aucune largeur après le carré). "Supprimer" restant le plus long des quatre libellés et
/// se trouvant justement sur cette colonne droite, AUCUNE nouvelle mesure n'est nécessaire — même
/// valeur, réutilisée telle quelle des deux côtés.
///
/// **Contrepartie assumée** : `content_width` (donc la largeur de FENÊTRE) grandit d'autant, et la
/// fenêtre Suivi étant centrée horizontalement sur cette largeur (`main.rs::anchor_position`), la
/// bande de tuiles visible se retrouve décalée d'environ la moitié de la réserve GAUCHE à DROITE
/// du centre réel de la fenêtre de jeu — même compromis déjà accepté pour l'élargissement
/// temporaire du toast (`TOAST_LAYER_WIDTH`, `toast_card`), ici permanent tant que la bande est
/// affichée plutôt que ponctuel.
///
/// **Remesurée le 2026-09-13 (infobulles par LIGNE, voir doc de module)** : plus aucune infobulle
/// latérale — celles du carré s'ouvrent au-dessus ou en dessous. La réserve ne servait alors qu'à
/// GAUCHE, et valait 48 px.
///
/// **Remesurée le soir du même jour (toutes les infobulles en dessous, ancrées sur le carré)** :
/// plus rien à gauche non plus — la fenêtre démarre au premier pixel des boutons, décision de la
/// veille — et la réserve ne vaut plus que pour la DROITE. Les quatre infobulles s'accrochent
/// maintenant au carré entier (voir `control_button_row`), large de `control_row_width` = 60 px :
/// « Supprimer (Ctrl+Shift+D) », le plus long des quatre libellés, mesure 140 px et se rabat
/// alignée sur le bord GAUCHE du carré (`BOTTOM_START`, faute de place à gauche pour la centrer),
/// il lui faut donc 140 − 60 = 80 px au-delà du carré. Arrondi à 88 px.
///
/// Deux entrées suffisent à les fournir (`TILE_GAP` + `TILE_SIZE` deux fois, 152 px) ; avec une
/// seule, la fenêtre gagne 12 px de large qu'elle ne peint pas — le prix d'une infobulle entière,
/// et elle reste transparente.
///
/// Le cas non couvert, assumé : « Quitter la sélection (Ctrl+Shift+D) », le libellé que « − »
/// prend pendant la sélection multiple, est bien plus long. Il se rabat alors sur ce que la
/// fenêtre offre — mais ce mode ouvre déjà sa propre bande sous les tuiles, et la fenêtre est
/// alors plus large que ces 88 px.
const CONTROL_TOOLTIP_RESERVE: f32 = 88.0;
/// Espace réservé de CHAQUE CÔTÉ de la rangée 1×4 du bandeau VIDE ([`ControlLayout::Row`]), pour
/// que l'infobulle du premier et du dernier bouton — ouverte EN DESSOUS, centrée sur son bouton
/// (`design::TooltipSide::Below`) — ait la place de s'afficher entière sans se rabattre. Même
/// raison d'être que [`CONTROL_TOOLTIP_RESERVE`] : la fenêtre Suivi est dimensionnée pile sur son
/// contenu, une popup ne peut pas se peindre en dehors.
///
/// Valeur mesurée (captures de `panels.rs::panneau_suivi_vide_boutons_en_ligne_infobulles_dessous`,
/// diff pixel avec le rendu non survolé) sur le plus long des quatre libellés, « Supprimer
/// (Ctrl+Shift+D) » : 140 px d'infobulle, soit 70 px de chaque côté du centre de son bouton ; le
/// centre du premier et du dernier bouton est à 16 px du bord de la rangée, il reste donc 54 px à
/// couvrir hors rangée. Arrondi à 64 px pour la marge d'erreur (anticrénelage, arrondi du texte).
const CONTROL_ROW_TOOLTIP_RESERVE: f32 = 64.0;

/// Disposition du carré de contrôle — décidée par le CONTENU du bandeau, voir doc de module
/// (refonte 2026-09-13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ControlLayout {
    /// Au moins une entrée suivie : carré 2×2, infobulles par ligne (dessus/dessous).
    Square,
    /// Aucune entrée, Suivi ACTIF : rangée 1×4 « + », « − », « Détails », « Options », infobulles
    /// en dessous.
    Row,
    /// Suivi DÉSACTIVÉ (case « Activer le suivi » décochée) : rangée 1×2 « Détails », « Options »
    /// — voir [`ControlLayout::for_state`] et la doc de module (2026-09-15).
    RowTrackingOff,
}

impl ControlLayout {
    /// Disposition à peindre : le Suivi coupé n'a que deux boutons à montrer, et l'emporte sur le
    /// décompte d'entrées (qui vaut alors zéro de toute façon, voir `main.rs`, `features.suivi`).
    fn for_state(entry_count: usize, tracking_enabled: bool) -> Self {
        if !tracking_enabled {
            ControlLayout::RowTrackingOff
        } else if entry_count == 0 {
            ControlLayout::Row
        } else {
            ControlLayout::Square
        }
    }

    /// Boutons par ligne et par colonne.
    fn columns(self) -> f32 {
        match self {
            ControlLayout::Square => 2.0,
            ControlLayout::Row => 4.0,
            ControlLayout::RowTrackingOff => 2.0,
        }
    }

    fn rows(self) -> f32 {
        match self {
            ControlLayout::Square => 2.0,
            ControlLayout::Row | ControlLayout::RowTrackingOff => 1.0,
        }
    }

    /// Réserve d'infobulle à DROITE du fond translucide, quand rien d'autre n'y fournit la place
    /// (voir `content_width`).
    ///
    /// **Plus rien à GAUCHE depuis le 2026-09-13** (retour utilisateur explicite, capture à
    /// l'appui) : « j'ai l'impression qu'il y a cinquante pixels à gauche des boutons, alors que
    /// le groupe de boutons c'est le démarrage de l'overlay [...] il faut que celui-ci démarre au
    /// début du premier bouton au niveau gauche, à partir du premier pixel du dessin des boutons,
    /// donc la petite bordure ». La contrepartie est admise dans le même message : sans place à
    /// gauche, `design::tooltip` ne peut plus CENTRER l'infobulle sur son bouton et se rabat
    /// alignée sur le bord de la fenêtre — « elles ne s'afficheront pas centrées mais alignées à
    /// partir de l'overlay, donc collées sur la droite au lieu d'être centrales, mais ce n'est pas
    /// problématique ». La réserve DROITE, elle, reste : elle ne décale pas le bord gauche, et
    /// sans elle une fenêtre au bandeau vide (116 px de contenu) serait plus étroite que la
    /// moindre infobulle — qui ne peut PHYSIQUEMENT pas se peindre hors de sa fenêtre.
    fn tooltip_reserve(self) -> f32 {
        match self {
            ControlLayout::Square => CONTROL_TOOLTIP_RESERVE,
            // La rangée du Suivi coupé n'affiche que « Détails » et « Options », deux libellés
            // plus courts que le « Supprimer (Ctrl+Shift+D) » sur lequel la réserve a été mesurée.
            ControlLayout::Row | ControlLayout::RowTrackingOff => CONTROL_ROW_TOOLTIP_RESERVE,
        }
    }
}

/// Largeur de contenu nécessaire pour afficher `entry_count` entrées + la colonne de contrôle
/// ("+"/"−" empilés), SANS la marge de fenêtre (`egui::Frame::NONE.inner_margin`, ajoutée côté
/// appelant) — utilisée par `main.rs` pour dimensionner dynamiquement la fenêtre Suivi (retour
/// utilisateur 2026-09-02 : « je ne veux pas de fond, je veux que ça reste transparent, mais [...]
/// l'overlay n'a pas plus de taille s'il n'y a pas besoin » — une fenêtre plus large que son
/// contenu reste cliquable/bloquante sur toute sa zone même là où rien n'est visible, l'utilisateur
/// ne peut alors pas deviner où s'arrête l'overlay). Seule source de vérité pour `TILE_SIZE`/
/// `TILE_GAP`/`CONTROL_BUTTON_SIZE` : `main.rs` ne les duplique pas.
///
/// Refonte 2026-09-06 : la colonne de contrôle vaut maintenant `CONTROL_BUTTON_SIZE` de large (les
/// deux boutons sont empilés, plus côte à côte) au lieu de `2 * TILE_SIZE + TILE_GAP` — et plus
/// aucune réserve `BADGE_OVERFLOW` : le compteur ne déborde plus de sa tuile (voir
/// `paint_count_inline`). `CONTROL_TOOLTIP_RESERVE` ajoutée le même jour (voir sa doc) : espace à
/// gauche de la colonne pour que l'infobulle "Ajouter"/"Supprimer" puisse réellement s'afficher à
/// gauche plutôt que de retomber à droite faute de place.
///
/// **Refonte 2026-09-06 (design system boutons icône)** : la colonne de contrôle utilise maintenant
/// `control_row_width` (un fond translucide autour des boutons empilés, voir `control_button_row`)
/// au lieu du seul `CONTROL_BUTTON_SIZE` — largeur quasi identique (le fond n'ajoute qu'une petite
/// marge de chaque côté), la disposition reste VERTICALE (retour utilisateur explicite : « plus et
/// moins doivent être verticaux, pas horizontaux comme Combat » — une première tentative les avait
/// passés en horizontal par erreur, corrigée le même jour).
///
/// **Refonte 2026-09-08** : le carré de contrôle passe de 1×2 à 2×2 boutons (voir doc de module,
/// déplacement Détails/Options depuis Combat) — `control_row_width` gagne une colonne (voir sa
/// doc), et n'est plus jamais omis même sans entrée (`entry_count == 0` continuait déjà à le
/// réserver AVANT ce changement, seul `show` ne le peignait pas — voir doc de module).
///
/// **Refonte 2026-09-08 (infobulles par colonne)** : la colonne DROITE du carré ("−"/"Options")
/// affichait son infobulle à DROITE — l'espace après le carré (`TILE_GAP + entries_width`,
/// jusqu'ici seulement un espacement visuel avant la première tuile) devait donc lui aussi
/// garantir au moins la réserve, MÊME SANS ENTRÉE. `.max(...)` plutôt qu'une simple addition :
/// quand les tuiles d'entrées fournissent déjà assez de largeur, aucun espace supplémentaire n'est
/// ajouté (le carré reste juste avant la première tuile, comme avant). Depuis le 2026-09-13 (carré
/// à infobulles dessus/dessous, réserve remesurée à 48 px), ce `.max` ne joue plus qu'en rangée
/// (bandeau vide) : en carré, une tuile au moins suit le carré, et 70 px > 48 px.
///
/// **Refonte 2026-09-13 (bandeau vide)** : sans entrée, le carré devient une rangée 1×4 dont les
/// infobulles s'ouvrent EN DESSOUS (voir doc de module, [`ControlLayout::Row`]) — la réserve de
/// chaque côté est alors `CONTROL_ROW_TOOLTIP_RESERVE`, celle d'une infobulle centrée sous le
/// premier ou le dernier bouton, et plus celle d'une infobulle latérale.
///
/// **Refonte 2026-09-13 (l'overlay démarre au premier bouton)** : plus AUCUNE réserve à GAUCHE —
/// voir [`ControlLayout::tooltip_reserve`], qui ne vaut plus que pour la droite. La fenêtre
/// commence donc au premier pixel du fond translucide du carré de contrôle, comme demandé ; la
/// marge interne gauche de la fenêtre Suivi (`render_content::paint_content`) est tombée à 0 dans
/// le même mouvement, sans quoi il serait resté 6 px de vide avant ce premier pixel.
///
/// **Refonte 2026-09-15 (Suivi coupé : rangée 1×2)** : `tracking_enabled` dit si la case « Activer
/// le Suivi » est cochée. Décochée, « + » et « − » ne sont plus peints du tout (voir doc de module
/// et [`control_button_row`]) — la fenêtre rétrécit d'autant, deux boutons de moins
/// ([`ControlLayout::RowTrackingOff`]), plutôt que de réserver la largeur d'une rangée dont la
/// moitié serait vide. Le décompte d'entrées ne suffit pas à le déduire : `main.rs` passe déjà une
/// liste vide dans ce cas, et un bandeau vide Suivi ACTIF garde bien ses quatre boutons.
pub fn content_width(entry_count: usize, tracking_enabled: bool) -> f32 {
    let layout = ControlLayout::for_state(entry_count, tracking_enabled);
    let entries_width = if entry_count == 0 {
        0.0
    } else {
        entry_count as f32 * TILE_SIZE + (entry_count as f32 - 1.0) * TILE_GAP
    };
    let right_of_control = (TILE_GAP + entries_width).max(layout.tooltip_reserve());
    let width =
        chrome_left(entry_count, tracking_enabled) + control_row_width(layout) + right_of_control;
    // En rangée, toutes les infobulles s'ouvrent centrées sous les boutons (voir
    // [`control_button_row`]) : la fenêtre doit loger la plus longue, celle du replacement de la
    // pastille — sans quoi elle passerait sur deux lignes au-dessus d'un Suivi coupé.
    if controls_in_row(entry_count, tracking_enabled) {
        width.max(ROW_TOOLTIP_MIN_WIDTH)
    } else {
        width
    }
}

/// Largeur minimale du bandeau couché en rangée : « Replacer à l'emplacement d'origine », la plus
/// longue de ses infobulles, mesurée à ~205 px sur les captures du 2026-09-28, plus une garde.
const ROW_TOOLTIP_MIN_WIDTH: f32 = 216.0;

/// **Colonne gardée à GAUCHE du bandeau couché pour la pastille** ([`chrome_pill`]) :
/// [`CHROME_RESERVE`] quand les boutons forment un carré, rien quand ils s'alignent en rangée
/// (bandeau vide, Suivi coupé) — la pastille se couche alors AU-DESSUS de la rangée, centrée
/// sur elle (demande utilisateur 2026-09-28, [`chrome_top`]).
pub fn chrome_left(entry_count: usize, tracking_enabled: bool) -> f32 {
    if controls_in_row(entry_count, tracking_enabled) {
        0.0
    } else {
        CHROME_RESERVE
    }
}

/// **Les boutons de contrôle s'alignent-ils en rangée ?** (bandeau vide, Suivi coupé) — la
/// pastille se couche alors sur eux ([`chrome_top`]) au lieu de se dresser à leur gauche.
pub fn controls_in_row(entry_count: usize, tracking_enabled: bool) -> bool {
    ControlLayout::for_state(entry_count, tracking_enabled) != ControlLayout::Square
}

/// **Rangée gardée AU-DESSUS du bandeau couché pour la pastille** — le pendant de
/// [`chrome_left`] quand les boutons s'alignent en rangée : [`CHROME_RESERVE`], zéro en carré.
pub fn chrome_top(entry_count: usize, tracking_enabled: bool) -> f32 {
    if controls_in_row(entry_count, tracking_enabled) {
        CHROME_RESERVE
    } else {
        0.0
    }
}

/// **Taille du contenu du bandeau VERTICAL** (2026-09-28), SANS la marge de fenêtre — le pendant
/// de [`content_width`] pour la colonne : la rangée de la poignée ([`CHROME_RESERVE`]), le bloc
/// de contrôle, puis les tuiles empilées, et la bande du bouton de suppression groupée pendant la
/// sélection multiple.
///
/// `max_tiles_height` plafonne la pile de tuiles (l'hôte le tire de la hauteur du jeu) : au-delà,
/// elle défile. La largeur garde toujours la place de la barre de défilement
/// (`design::ScrollArea::reserve`) — une colonne qui s'élargirait quand la barre apparaît
/// changerait de taille avec son propre contenu.
pub fn vertical_content_size(
    entry_count: usize,
    tracking_enabled: bool,
    select_open: bool,
    max_tiles_height: f32,
) -> egui::Vec2 {
    let layout = ControlLayout::for_state(entry_count, tracking_enabled);
    let control = control_block_size(layout, true);
    let tiles = if entry_count == 0 {
        0.0
    } else {
        let full = entry_count as f32 * TILE_SIZE + (entry_count as f32 - 1.0) * TILE_GAP;
        TILE_GAP + full.min(max_tiles_height.max(TILE_SIZE))
    };
    let column = (TILE_SIZE + strip_scroll_area().reserve()).max(control.x);
    let width = if select_open {
        column.max(BULK_BUTTON_MIN_WIDTH)
    } else {
        column
    };
    let height = CHROME_RESERVE
        + control.y
        + tiles
        + if select_open {
            SELECTION_BAR_HEIGHT
        } else {
            0.0
        };
    egui::vec2(width, height)
}

/// Largeur de la colonne réservée à la pastille de la poignée, à GAUCHE du bandeau horizontal —
/// ou hauteur de sa rangée, au-dessus du bandeau vertical (voir [`chrome_pill`]) : l'épaisseur de
/// la pastille plus l'air qui la sépare du carré de contrôle.
pub const CHROME_RESERVE: f32 = CHROME_THICKNESS + CHROME_MARGIN;

/// Épaisseur de la pastille de la poignée : un glyphe et son rembourrage — les cotes de la
/// pastille du Récap (`panels::recap::paint_actions_row`) : mêmes commandes, même matière.
const CHROME_THICKNESS: f32 = CHROME_ICON_SIZE + 2.0 * CHROME_PADDING;
const CHROME_ICON_SIZE: f32 = 14.0;
const CHROME_PADDING: f32 = 4.0;
/// Écart entre deux glyphes de la pastille.
const CHROME_GAP: f32 = 6.0;
/// Air entre la pastille et le carré de contrôle.
const CHROME_MARGIN: f32 = 4.0;

/// Largeur du fond translucide derrière le carré de contrôle (voir `control_button_row`) — DEUX
/// boutons de large depuis la refonte 2026-09-08 (carré 2×2 : "+"/"−" en haut, "Options"/"Détails"
/// en dessous, voir doc de module), QUATRE pour la rangée du bandeau vide (2026-09-13,
/// [`ControlLayout::Row`]) — plus une marge symétrique de `CONTROL_BUTTON_GAP` de chaque côté et
/// entre les colonnes — MÊME formule que `control_row_height`, à la dimension près. Fonction plutôt
/// que constante : combine deux `const f32`, une multiplication de `f32` en contexte `const`
/// restant plus fragile à faire évoluer ici qu'un simple appel.
fn control_row_width(layout: ControlLayout) -> f32 {
    control_block_size(layout, false).x
}

/// Taille du fond translucide du carré de contrôle, dans l'orientation du bandeau : **vertical,
/// les rangées se dressent en colonnes** (quatre boutons l'un sous l'autre au bandeau vide, deux
/// quand le Suivi est coupé) ; le carré 2×2 reste un carré.
fn control_block_size(layout: ControlLayout, vertical: bool) -> egui::Vec2 {
    let (columns, rows) = if vertical {
        (layout.rows(), layout.columns())
    } else {
        (layout.columns(), layout.rows())
    };
    let span = |count: f32| CONTROL_BUTTON_GAP * (count + 1.0) + CONTROL_BUTTON_SIZE * count;
    egui::vec2(span(columns), span(rows))
}

/// Hauteur du même fond translucide — les lignes de boutons empilées (voir `control_row_width`)
/// plus une marge symétrique en haut/bas et l'écart entre les lignes.
fn control_row_height(layout: ControlLayout) -> f32 {
    control_block_size(layout, false).y
}

/// De combien le carré de contrôle descend pour que son centre tombe sur celui des tuiles.
///
/// Demande du 2026-09-13, dernier ajustement du bandeau : « le carré de boutons est mis au même
/// niveau en haut qu'un item slot, sauf qu'un item slot est plus haut que le carré. J'aimerais
/// qu'il soit aligné au milieu de manière verticale ». Les cotes le disent : une tuile fait 64 px
/// (`tokens::ITEM_SLOT_SIZE`), le carré 60 (`4 × 3` de marge + `24 × 2` de bouton) — 4 px d'écart,
/// tous en bas tant que les deux hauts sont alignés. Le carré descend donc de 2 px.
///
/// **En RANGÉE, rien à centrer** : le bandeau est alors vide, il n'y a aucune tuile en face, et
/// descendre la rangée de 16 px remettrait précisément le vide que la journée a passé à retirer
/// (voir doc de module).
///
/// L'autre proposition faite le même jour — porter les boutons à 26 px pour que le carré fasse un
/// 64 × 64 exact, de la taille d'une case du jeu — reste ouverte et **ne demande pas de défaire
/// ceci** : à cette taille, l'écart est nul et cette fonction rend 0. Planches de comparaison dans
/// `overlay-testkit/examples/bandeau-carre-hauteur.rs`.
fn control_row_centering(layout: ControlLayout) -> f32 {
    match layout {
        ControlLayout::Square => ((TILE_SIZE - control_row_height(layout)) / 2.0).max(0.0),
        ControlLayout::Row | ControlLayout::RowTrackingOff => 0.0,
    }
}

// Jetons repris de `:root` (`styles.css`, thème sombre par défaut — seul thème que l'overlay
// reproduit pour l'instant). Ils vivent depuis le 2026-09-12 dans la section `OVERLAY_*` de
// `design::tokens` : deux de ces valeurs existaient aussi dans `panels::combat`, et une recopie
// n'est pas un lien.
//
// `--text-muted` (cible grisée d'un décompte, texte des tuiles « + » / « − »). `--surface-well` et
// `--border-strong` sont partis avec `style_thin_scrollbar` le 2026-09-13 : ils n'habillaient plus
// que la poignée de l'ancienne barre de défilement, que `design::scroll_area` peint désormais avec
// les teintes du jeu (voir `strip_scroll_area`).
use crate::design::tokens::OVERLAY_TEXT_MUTED as TEXT_MUTED;

// `--accent` — bordure ET titre du toast (`loot-alert-card`/`loot-alert-title`,
// `loot-alert.component.css`), les deux réutilisent le même jeton quel que soit `reason`. Repris du
// jeton partagé : voir `tokens::OVERLAY_ACCENT`.
use crate::design::tokens::OVERLAY_ACCENT as ACCENT;
// `--surface-raised` (fond du toast, `loot-alert-card` — dégradé à deux arrêts IDENTIQUES côté web,
// donc simple aplat ici), `--text-bright` (nom de l'objet ou du monstre, `loot-alert-name`), et les
// deux teintes du bouton de fermeture au repos puis survolé (`loot-alert-close`). Ces deux
// dernières étaient recopiées à l'identique dans `panels::combat`.
use crate::design::tokens::{
    OVERLAY_SURFACE_RAISED as SURFACE_RAISED, OVERLAY_TEXT_BRIGHT as TEXT_BRIGHT,
    OVERLAY_TINT_MEDIUM as TINT_MEDIUM, OVERLAY_TINT_STRONG as TINT_STRONG,
};

/// Largeur maximale du message dans une carte de chat (`WatchlistToastReason::Chat`) avant retour
/// à la ligne — [`TOAST_LAYER_WIDTH`] élargie d'un tiers : au-delà, la carte masquerait trop du
/// jeu (maquette du 2026-09-13).
pub const CHAT_CARD_TEXT_MAX_WIDTH: f32 = 420.0;
/// Corps du canal en légende de la carte de chat — plus grand que sur les tuiles (11 px) : à
/// distance, par-dessus le jeu, 11 px ne se lit pas (retour du 2026-09-14). Choisi parmi
/// 15/16/17 sur captures.
const CHAT_CARD_LEGEND_FONT_SIZE: f32 = 16.0;
/// Corps de la ligne « Recherche : « gelano » » de la carte de chat — celui du message en
/// dessous (retour utilisateur du 2026-09-14 : 12 px ne se lisait pas par-dessus le jeu), en
/// italique synthétisé par epaint (aucune fonte italique n'est embarquée) et dans le gris des
/// légendes.
const CHAT_CARD_WORD_FONT_SIZE: f32 = 14.0;
/// Marge verticale du contenu de la carte de chat, plus haute que `CARD_PAD_V` : la légende mord
/// sur la bordure haute, le mot doit en rester décollé.
const CHAT_CARD_PAD_V: f32 = 12.0;
/// Côté de la CASE réservée à la bulle « répondre en privé » (`DsIcon::Message`) — nettement plus
/// grande que la croix des autres cartes (18 px) : c'est une action à découvrir, elle doit se voir
/// cliquable (demande utilisateur du 2026-09-14). C'est elle qui entre dans [`CHAT_CARD_WIDTH`],
/// dans la hauteur plancher de la carte et dans le centre de la bulle ; la taille à laquelle le
/// glyphe est PEINT dans cette case est [`CHAT_CARD_ICON_INK`].
const CHAT_CARD_ICON_SIZE: f32 = 26.0;

/// Côté auquel le glyphe de la bulle est peint dans sa case — **21,4 px, et ce n'est pas un
/// rétrécissement**.
///
/// Le fichier du glyphe est arrivé le 2026-09-14 avec une marge transparente (canevas 28 × 28 pour
/// une encre de 22 × 19). `glyph_fit` mettant le CANEVAS à l'échelle, les 26 px de la case n'en
/// peignaient que 20,4 d'encre — c'est cette bulle-là que l'utilisateur a validée. Le glyphe ayant
/// été détouré depuis (canevas 23 × 19, l'invariant que
/// `les_glyphes_d_icone_sont_detoures_au_pixel_pres` vérifie), la même bulle se redemande à
/// `26 × 23 / 28 ≈ 21,4`. Séparer les deux cotes garde la carte au pixel près : la case tient la
/// géométrie, l'encre ne décale plus rien en changeant.
const CHAT_CARD_ICON_INK: f32 = 21.4;
/// Écart entre la colonne de texte et la bulle.
const CHAT_CARD_ICON_GAP: f32 = 14.0;
/// Rayon du halo cyan peint derrière la bulle survolée — aussi le demi-côté de sa zone de clic.
const CHAT_CARD_ICON_HALO: f32 = 21.0;
/// Opacité du halo — l'accent du bandeau très dilué : une lueur, pas un socle.
const CHAT_CARD_ICON_HALO_ALPHA: f32 = 0.22;
/// Largeur **fixe** de la carte de chat, quelle que soit la longueur du message : la colonne de
/// texte à [`CHAT_CARD_TEXT_MAX_WIDTH`], la bulle, les marges. Seule la hauteur suit le texte
/// (demande utilisateur du 2026-09-14 : une carte d'un mot fait la même largeur qu'une de trois
/// lignes).
const CHAT_CARD_WIDTH: f32 = CARD_PAD_LEFT
    + CHAT_CARD_TEXT_MAX_WIDTH
    + CHAT_CARD_ICON_GAP
    + CHAT_CARD_ICON_SIZE
    + CARD_PAD_LEFT;

/// Largeur de la couche de confettis (`.confetti-layer`, `loot-alert.component.css`) — reprise
/// telle quelle du web (320px), centrée sur le même axe que la carte : `main.rs::
/// watchlist_target_width` s'en sert pour élargir la fenêtre Suivi le temps qu'un toast est
/// affiché, sans quoi les confettis les plus excentrés seraient rognés par le bord de fenêtre.
pub const TOAST_LAYER_WIDTH: f32 = 320.0;
/// Hauteur SUPPLÉMENTAIRE à réserver sous la bande de tuiles quand un toast est affiché (carte +
/// dépassement des confettis, voir `toast_card`) — ajoutée par `main.rs::watchlist_target_height`
/// à la hauteur de base, seulement tant qu'un toast est actif (voir `is_active`), pour ne pas
/// garder en permanence une zone de fenêtre cliquable/bloquante plus grande que nécessaire (même
/// principe que `watchlist_target_width` pour la largeur).
pub const TOAST_AREA_HEIGHT: f32 = 170.0;

/// Hauteur SUPPLÉMENTAIRE à réserver sous la bande quand la sélection multiple est ouverte — le
/// bouton de suppression groupée et sa gouttière. Même mécanique que [`TOAST_AREA_HEIGHT`] :
/// l'hôte l'ajoute à la hauteur de base tant que le mode est ouvert (`main.rs::
/// watchlist_target_height`), et la fenêtre se rétracte en le quittant. Une fenêtre qui garderait
/// cette bande en permanence bloquerait des clics du jeu pour rien.
pub const SELECTION_BAR_HEIGHT: f32 = BULK_BUTTON_HEIGHT + BULK_BUTTON_GAP;
/// Hauteur du bouton de suppression groupée — celle de son jumeau de l'onglet « Suivi »
/// (`panels::suivi_tab::list_header`), à qui il emprunte aussi son libellé et sa variante.
const BULK_BUTTON_HEIGHT: f32 = 28.0;
/// Largeur minimale du même bouton — « Supprimer tout » est le plus long de ses deux libellés.
const BULK_BUTTON_MIN_WIDTH: f32 = 150.0;
/// Gouttière entre la bande de tuiles et le bouton.
const BULK_BUTTON_GAP: f32 = 8.0;

/// **Une célébration en cours** — une entrée qui vient d'aboutir et que la bande fête avant de la
/// laisser partir (2026-09-17, voir `design::item_slot::completion`).
///
/// Ce n'est pas la même chose que le toast : le toast dit CE QUI s'est passé, n'importe où à
/// l'écran, et disparaît ; la célébration se joue SUR la tuile, et se termine par un retrait.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Celebration {
    /// Clé de l'entrée (`panels::suivi_tab::key_of`) — pas l'entrée elle-même : son compteur
    /// vient justement de changer, et il changera encore si l'objet retombe.
    key: String,
    /// Instant du franchissement du seuil — l'origine de l'animation.
    started_at: std::time::Instant,
    /// La tuile joue-t-elle l'animation ? Faux quand la case « Activer l'animation de complétion »
    /// est décochée — l'entrée est alors retirée sans rien montrer.
    animate: bool,
    /// Quand retirer l'entrée. `None` quand la case « Supprimer les éléments suivis lorsqu'ils
    /// sont complétés » est décochée : la tuile célèbre (si elle le doit) et reste.
    remove_at: Option<std::time::Instant>,
}

/// **Les célébrations en cours**, portées par l'hôte et prêtées à [`show`] — comme
/// [`WatchlistSelection`], et pour une raison plus forte encore : le **retrait ne dépend pas du
/// rendu**.
///
/// Décision utilisateur du 2026-09-17 : « le retrait est une conséquence du seuil, pas de
/// l'animation ». Une célébration qui se joue pendant que la fenêtre Suivi est masquée, ou avec le
/// Suivi coupé, doit quand même retirer l'entrée à son terme. C'est donc l'hôte qui fait avancer
/// cette liste, sur son tick, et le panneau qui la consulte quand il peint — jamais l'inverse.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WatchlistCompletions {
    en_cours: Vec<Celebration>,
}

impl WatchlistCompletions {
    /// Note qu'une entrée vient d'aboutir — `now` est l'instant du franchissement, `delay` le
    /// temps à laisser à la célébration (voir
    /// `panels::suivi_tab::CompletionSettings::removal_delay_seconds`), et `remove` si l'entrée
    /// doit partir au bout.
    ///
    /// **Une même clé ne célèbre qu'une fois à la fois** : un objet ramassé deux fois dans le même
    /// lot ne peut pas franchir deux fois son seuil (le moteur n'alerte que sur le franchissement),
    /// mais une entrée remise à sa cible depuis le site pendant la célébration le pourrait — la
    /// seconde remplace alors la première plutôt que de superposer deux animations sur une tuile.
    pub fn push(&mut self, key: String, now: std::time::Instant, delay: f32, remove: bool) {
        let celebration = Celebration {
            started_at: now,
            animate: delay > 0.0,
            remove_at: remove.then(|| now + std::time::Duration::from_secs_f32(delay)),
            key,
        };
        match self.en_cours.iter_mut().find(|c| c.key == celebration.key) {
            Some(deja) => *deja = celebration,
            None => self.en_cours.push(celebration),
        }
    }

    /// Depuis combien de secondes cette entrée célèbre — `None` si elle ne célèbre pas, ou si son
    /// animation est finie (ou n'a jamais été demandée).
    ///
    /// C'est ce que [`show`] passe à `design::item_slot().completion(…)`.
    pub fn elapsed(&self, key: &str, now: std::time::Instant) -> Option<f32> {
        let celebration = self.en_cours.iter().find(|c| c.key == key)?;
        if !celebration.animate {
            return None;
        }
        let elapsed = now
            .saturating_duration_since(celebration.started_at)
            .as_secs_f32();
        (elapsed < design::tokens::ITEM_SLOT_COMPLETION_DURATION).then_some(elapsed)
    }

    /// Y a-t-il une animation en cours à cet instant ? L'hôte s'en sert pour ne redessiner à
    /// 60 Hz **que** le temps d'une célébration — le reste du temps, la bande garde son rythme.
    pub fn is_animating(&self, now: std::time::Instant) -> bool {
        self.en_cours
            .iter()
            .any(|c| self.elapsed(&c.key, now).is_some())
    }

    /// Retire de la liste tout ce qui est arrivé à terme, et **rend les clés des entrées à
    /// supprimer** — à l'hôte de construire la liste amputée et de l'envoyer au moteur.
    ///
    /// Une célébration sans retrait (`remove_at` à `None`) est simplement oubliée quand son
    /// animation est finie : elle n'a plus rien à dire, et la garder ferait grossir la liste à
    /// chaque objet suivi jusqu'à la fin de la session.
    pub fn drain_due(&mut self, now: std::time::Instant) -> Vec<String> {
        let mut a_retirer = Vec::new();
        self.en_cours
            .retain(|celebration| match celebration.remove_at {
                Some(echeance) if echeance <= now => {
                    a_retirer.push(celebration.key.clone());
                    false
                }
                Some(_) => true,
                // Sans retrait : on la garde le temps de l'animation, pas au-delà. Le calcul est
                // refait ici plutôt qu'appelé sur `self` — `retain` tient déjà la liste.
                None => {
                    celebration.animate
                        && now
                            .saturating_duration_since(celebration.started_at)
                            .as_secs_f32()
                            < design::tokens::ITEM_SLOT_COMPLETION_DURATION
                }
            });
        a_retirer
    }
}

/// **La sélection multiple du bandeau** — ouverte par le « − » du carré de contrôle ou par
/// `Ctrl+Shift+D`, refermée par le même geste.
///
/// Porté par l'hôte et prêté à [`show`], comme tout état de cette UI : un panneau peint et rend
/// compte, il ne retient rien (§17.3 bis du plan). Ici la raison est concrète — le raccourci
/// clavier est global, il arrive par la boucle d'événements de l'hôte, jamais par le `Ui`.
///
/// **Les clés, pas les entrées.** Une entrée peut être ramassée pendant que la sélection est
/// ouverte : son compteur change, l'entrée aussi. La clé, elle, ne bouge pas — c'est
/// `panels::suivi_tab::entry_key`, le miroir de `watchlistEntryKey` du web, partagé avec l'onglet
/// pour que les deux écrans désignent la même chose de la même façon.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WatchlistSelection {
    open: bool,
    picked: Vec<String>,
}

impl WatchlistSelection {
    /// Ouvre ou referme le mode. **Referme toujours sur une sélection vide** : rouvrir sur des
    /// tuiles cochées de la dernière fois ferait porter au geste une intention qui n'est plus là.
    pub fn toggle_mode(&mut self) {
        self.open = !self.open;
        self.picked.clear();
    }

    /// Referme le mode — après une suppression, ou quand la liste se vide sous lui.
    pub fn close(&mut self) {
        self.open = false;
        self.picked.clear();
    }

    /// Le mode est-il ouvert ?
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Coche ou décoche une tuile.
    fn toggle(&mut self, cle: String) {
        match self.picked.iter().position(|k| *k == cle) {
            Some(pos) => {
                self.picked.remove(pos);
            }
            None => self.picked.push(cle),
        }
    }

    fn contains(&self, cle: &str) -> bool {
        self.picked.iter().any(|k| k == cle)
    }
}

const CARD_ROUNDING: f32 = 12.0;
const CARD_BORDER_WIDTH: f32 = 1.0;
const CARD_PAD_V: f32 = 10.0;
const CARD_PAD_LEFT: f32 = 16.0;
/// Plus large qu'à gauche : réserve la place du bouton de fermeture (coin haut-droit, voir
/// `close_rect`) — miroir de `padding: 10px 30px 10px 18px` (`loot-alert-card`).
const CARD_PAD_RIGHT: f32 = 28.0;
const CARD_ICON_GAP: f32 = 10.0;
/// Écart vertical entre le titre et le nom — miroir de l'empilement `flex-direction: column` sans
/// gap explicite de `.loot-alert-text` (léger espace naturel entre deux lignes de texte).
const CARD_TEXT_GAP: f32 = 2.0;
/// Écart entre le bas de la bande de tuiles et le haut de la carte.
const CARD_TOP_GAP: f32 = 12.0;
const CLOSE_BTN_SIZE: f32 = 18.0;
const CLOSE_BTN_ROUNDING: f32 = 4.0;
const CLOSE_BTN_MARGIN: f32 = 4.0;
/// Durée de l'animation d'entrée — miroir de `@keyframes loot-pop` (0.35s). `egui` n'exprimant pas
/// de transformation `scale`, l'entrée est ici un fondu + léger glissement vertical plutôt qu'un
/// vrai zoom (voir `toast_card`).
const POP_DURATION: f32 = 0.35;
/// Glissement vertical de l'entrée : la carte part de `POP_SLIDE` plus bas et remonte à sa place
/// pendant [`POP_DURATION`].
const POP_SLIDE: f32 = 10.0;
/// Décalage vertical de l'ombre portée de la carte de ramassage/décompte (`toast_card`).
const TOAST_SHADOW_OFFSET: f32 = 6.0;
/// Les confettis démarrent au-dessus du haut de la carte — miroir de `top: -10px` du calque de
/// confettis relatif au conteneur, dont le `margin-top: 40px` pousse la carte plus bas (ici
/// ramené à une valeur plus modeste, la fenêtre Suivi ayant nettement moins de hauteur disponible
/// qu'une page web).
const CONFETTI_TOP_OVERSHOOT: f32 = 18.0;
/// Distance de chute d'un confetti — réduite par rapport aux 220px web (`translateY(220px)`,
/// `@keyframes confetti-fall`) pour tenir dans `TOAST_AREA_HEIGHT`.
const CONFETTI_FALL_HEIGHT: f32 = 120.0;
/// Même taille que `.confetti-piece` (8x8px, `loot-alert.component.css`).
const CONFETTI_SIZE: f32 = 8.0;

/// Dépendances de rendu communes à ce panneau (icônes UI génériques, catalogue, store/cache
/// d'icônes réelles) — regroupées ici pour que `show` reste sous la limite clippy
/// `too_many_arguments` une fois `now` ajouté (horloge injectable, voir sa doc et celle de
/// `is_active`) : même motif que `RenderContent`/`AppState` (`main.rs`), pas un
/// `#[allow(clippy::too_many_arguments)]`.
pub struct WatchlistAssets<'a> {
    pub icons: &'a UiIcons,
    pub catalog: &'a CatalogIndex,
    pub remote_icons: &'a RemoteIconStore,
    pub remote_icon_textures: &'a mut RemoteIconTextures,
    /// Raccourcis EFFECTIFS (personnalisables depuis le 2026-09-13, voir `crate::shortcuts`) —
    /// affichés entre parenthèses dans l'infobulle de chaque bouton du carré de contrôle, à
    /// l'image du jeu. Passés par l'hôte à chaque frame plutôt que recopiés en dur ici : une
    /// infobulle qui annoncerait encore `Ctrl+Shift+O` après personnalisation serait pire que pas
    /// d'infobulle du tout.
    pub shortcuts: &'a ShortcutBindings,
}

/// **Ce que l'hôte retient du bandeau entre deux frames** — prêté à [`show`], qui ne garde rien
/// (§17.3 bis du plan).
///
/// Deux états qui n'ont pas la même raison de vivre chez l'hôte, et les deux sont bonnes :
/// [`WatchlistSelection`] parce que son raccourci clavier est **global** et arrive par la boucle
/// d'événements, jamais par le `Ui` ; [`WatchlistCompletions`] parce que le retrait qu'elle
/// déclenche **ne doit pas dépendre du rendu** (voir sa doc).
///
/// Une structure plutôt que deux paramètres de plus, pour la même raison que [`WatchlistAssets`] :
/// `show` touchait la limite d'arguments de clippy. Les regrouper n'est pas qu'une commodité —
/// ils voyagent ensemble depuis l'hôte et se lisent ensemble au rendu d'une tuile.
pub struct WatchlistPanelState<'a> {
    pub selection: &'a mut WatchlistSelection,
    pub completions: &'a WatchlistCompletions,
    /// Orientation, déplacement et côté des infobulles (2026-09-28) — voir [`WatchlistChrome`].
    pub chrome: WatchlistChrome,
}

/// **Ce que l'hôte sait du bandeau et que le panneau ne peut pas savoir** (2026-09-28) : couché
/// ou dressé, déjà déplacé ou non, et de quel côté il s'ouvre. Même principe que
/// `panels::recap::RecapChrome` : le panneau ne garde aucun état et ne connaît pas sa position à
/// l'écran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WatchlistChrome {
    /// **Bandeau vertical** (`config::OverlayConfig::watchlist_vertical`) : les tuiles
    /// s'empilent sous le carré de contrôle au lieu de s'aligner à sa droite.
    pub vertical: bool,
    /// **Le bandeau a une position à lui** (`config::OverlayConfig::watchlist_position`
    /// renseignée) : seule condition d'affichage du glyphe de replacement — replacer un bandeau
    /// qui est déjà à son ancrage d'origine n'aurait rien à faire.
    pub moved: bool,
    /// **Côté des infobulles et du toast du bandeau vertical** — vers le centre du jeu, calculé
    /// par l'hôte (`watchlist_placement::side`). Sans objet à l'horizontale, où tout s'ouvre en
    /// dessous.
    pub side: crate::watchlist_placement::Side,
    /// **Bandeau couché en rangée, collé au bord BAS du jeu** (2026-09-28, calculé par l'hôte :
    /// `watchlist_placement::Plan::flipped`) : l'ordre s'inverse — les infobulles s'ouvrent
    /// au-dessus de la rangée et la pastille passe dessous, faute de place sous le bandeau.
    pub flipped: bool,
}

impl WatchlistChrome {
    /// Le côté d'infobulle de tout ce que le bandeau porte : en dessous à l'horizontale (voir la
    /// doc de module, refonte du 2026-09-13), vers le centre du jeu à la verticale.
    fn tooltip_side(self) -> design::TooltipSide {
        match (self.vertical, self.side) {
            (false, _) if self.flipped => design::TooltipSide::Above,
            (false, _) => design::TooltipSide::Below,
            (true, crate::watchlist_placement::Side::Left) => design::TooltipSide::Left,
            (true, crate::watchlist_placement::Side::Right) => design::TooltipSide::Right,
        }
    }
}

/// Renvoie `true` quand l'utilisateur vient de fermer le toast affiché (clic sur la carte ou sur
/// sa croix, voir `toast_card`) — `main.rs::window_event` est seul à détenir un accès en écriture
/// à l'`ArcSwap` du toast, donc seul à pouvoir agir sur ce signal.
///
/// `now` : voir la doc de `is_active` — même horloge injectable, propagée jusqu'à `toast_card`
/// (fondu d'entrée, chute des confettis).
///
/// **2026-09-08 (modale Options)** : `show` renvoie désormais [`WatchlistOutcome`] plutôt qu'un
/// simple `bool` — le clic sur "Options" (`control_button_row`) doit remonter jusqu'à
/// `render_content::paint_content`, qui seul peut déclencher l'ouverture d'une fenêtre OS dédiée
/// (`main.rs`/`bin/wakfu-companion-overlay-x11.rs`, nouveau cas `OverlayKind::Options`) ;
/// `close_toast` garde exactement son rôle d'avant (fermeture du toast, voir plus bas). Le clic sur
/// "+" remonte de la même façon depuis le 2026-09-13 ([`WatchlistOutcome::open_watchlist`]) : même
/// mécanisme, pour ouvrir la même fenêtre sur un autre onglet.
///
/// `tracking_enabled` : état de la case « Activer le suivi » (`panels::feature_switch`). Décochée,
/// `entries` est vide (l'hôte n'en transmet aucune, voir `main.rs`) ET les boutons « + »/« − »
/// disparaissent du bandeau — retour utilisateur du 2026-09-15, voir [`control_button_row`]. Les
/// deux informations ne se déduisent pas l'une de l'autre : un bandeau vide Suivi ACTIF garde ses
/// quatre boutons.
pub fn show(
    ui: &mut egui::Ui,
    assets: WatchlistAssets<'_>,
    entries: &[WatchlistEntry],
    tracking_enabled: bool,
    etat: WatchlistPanelState<'_>,
    toast: Option<&WatchlistToast>,
    now: std::time::Instant,
) -> WatchlistOutcome {
    let WatchlistPanelState {
        selection,
        completions,
        chrome,
    } = etat;
    let WatchlistAssets {
        icons,
        catalog,
        remote_icons,
        remote_icon_textures,
        shortcuts,
    } = assets;
    // Le carré de contrôle ("+"/"−"/"Options"/"Détails", voir `control_button_row`) est peint
    // INCONDITIONNELLEMENT depuis la refonte 2026-09-08 (voir doc de module) — Options/Détails
    // doivent rester atteignables même sans aucune entrée suivie, contrairement aux tuiles
    // d'entrées elles-mêmes (`entries.iter()` ci-dessous, seule partie encore vide si `entries`
    // l'est). Un ramassage à son activé (`overlay_engine::profile`, INDÉPENDANT de la watchlist)
    // doit de toute façon pouvoir déclencher un toast même sans entrée suivie — cette garde ne
    // s'est donc jamais étendue au toast, peint plus bas hors de ce bloc.
    let mut style = (**ui.style()).clone();
    style_strip(&mut style);
    ui.set_style(style);

    // Renseigné par `control_button_row` dans la fermeture ci-dessous (voir la doc de `show`) —
    // `false` par défaut : aucune raison de rouvrir la modale si elle l'est déjà tant que
    // l'utilisateur n'a pas recliqué sur "+"/"Options".
    let mut open_watchlist = false;
    let mut open_options = false;
    let mut open_history = false;
    // La liste peut se vider sous un mode resté ouvert (retrait depuis la fenêtre Options, ou
    // dernière entrée supprimée ici même) : une bande de sélection sans tuile à cocher n'a plus
    // d'objet, et son bouton « Supprimer tout » agirait sur rien.
    if entries.is_empty() {
        selection.close();
    }
    // Ce que les tuiles récoltent pendant qu'elles se peignent, appliqué après la `ScrollArea` :
    // `selection` est emprunté par la fermeture de rendu tant qu'elle peint.
    let mut harvest = TileHarvest::default();
    let mut bascule_mode = false;
    let side = chrome.tooltip_side();
    let layout = ControlLayout::for_state(entries.len(), tracking_enabled);
    let orientation = ControlOrientation {
        vertical: chrome.vertical,
        side,
    };
    let mut deps = TileDeps {
        icons,
        catalog,
        remote_icons,
        remote_icon_textures,
    };

    // **Les boutons ne défilent pas, les tuiles si.** Le carré de contrôle est peint DEHORS, dans
    // la rangée qui porte la zone défilante — retour utilisateur explicite 2026-09-13, capture à
    // l'appui d'un bandeau bien rempli : « la scrollbar ne doit pas scroller les boutons, les
    // boutons sont fixes ; il devrait y avoir un conteneur qui affiche les éléments suivis, un peu
    // comme le scroll pour les ennemis », où seuls les portraits défilent dans un cadre immobile
    // (`panels::combat_frame_scroll`). Jusque-là, le carré était le PREMIER enfant de la
    // `ScrollArea` : défiler la bande le faisait sortir de l'écran avec les tuiles, et les quatre
    // actions du bandeau devenaient inatteignables tant qu'on ne revenait pas au début.
    let mut strip_rect = egui::Rect::NOTHING;
    // Le bloc des boutons de contrôle tel que peint : la pastille y accroche ses infobulles (voir
    // [`chrome_pill`]).
    let mut control_rect = egui::Rect::NOTHING;
    // Bandeau couché dont les boutons s'alignent en rangée : la pastille se couche au-dessus
    // d'eux, centrée — dessous quand le bandeau est collé au bas du jeu — au lieu de se dresser à
    // leur gauche (demande utilisateur 2026-09-28, voir [`chrome_pill`]).
    let pill_row = !chrome.vertical && layout != ControlLayout::Square;
    // Où la pastille de la poignée se pose (voir [`chrome_pill`]) : la colonne gardée à gauche du
    // bandeau couché, la rangée gardée au-dessus du bandeau dressé.
    let pill_origin;
    if chrome.vertical {
        // L'espacement automatique d'egui, VERTICAL cette fois (voir `style_strip`, qui ne retire
        // que l'horizontal) : sans ça, chaque écart explicite gagne 4 px cachés et la pile déborde
        // de la hauteur que `vertical_content_size` a donnée à la fenêtre.
        ui.spacing_mut().item_spacing.y = 0.0;
        pill_origin = ui.cursor().min;
        ui.add_space(CHROME_RESERVE);
        let clicks = control_button_row(ui, shortcuts, layout, selection.is_open(), orientation);
        open_watchlist = clicks.add;
        open_options = clicks.options;
        open_history = clicks.details;
        bascule_mode = clicks.remove;
        control_rect = clicks.rect;
        if !entries.is_empty() {
            ui.add_space(TILE_GAP);
            // La pile occupe la largeur de la colonne, barre de défilement comprise, et la
            // hauteur que l'hôte a donnée à la fenêtre — il l'a taillée sur
            // `vertical_content_size`, qui plafonne la pile.
            let height = ui.available_height()
                - if selection.is_open() {
                    SELECTION_BAR_HEIGHT
                } else {
                    0.0
                };
            let width = TILE_SIZE + strip_scroll_area().reserve();
            let (column, _) =
                ui.allocate_exact_size(egui::vec2(width, height.max(0.0)), egui::Sense::hover());
            let mut column_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(column)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            let strip = design::scroll_area("watchlist-strip-vertical")
                .axis(design::ScrollAxis::Vertical)
                .outer_margin(STRIP_SCROLLBAR_OUTER_MARGIN)
                .show_output(&mut column_ui, |ui| {
                    ui.vertical(|ui| {
                        paint_entry_tiles(
                            ui,
                            &mut deps,
                            entries,
                            selection,
                            completions,
                            now,
                            side,
                            &mut harvest,
                        );
                    });
                });
            strip_rect = strip.inner_rect;
        }
    } else {
        if pill_row {
            if chrome.flipped {
                // Collé au bas du jeu : la rangée et sa pastille descendent au pied de la fenêtre,
                // la place des infobulles passe au-dessus. Le toast, lui, reste sous le tout.
                let toast_area = match toast {
                    Some(toast) if is_active(Some(toast), now) => measure_toast(ui.ctx(), toast).y,
                    _ => 0.0,
                };
                ui.add_space(
                    (ui.available_height()
                        - toast_area
                        - control_row_height(layout)
                        - CHROME_RESERVE)
                        .max(0.0),
                );
            } else {
                // La rangée de la pastille, gardée en permanence au-dessus des boutons.
                ui.add_space(CHROME_RESERVE);
            }
        }
        ui.horizontal_top(|ui| {
            // La colonne de la pastille, gardée en permanence à côté du carré ; en rangée, elle
            // passe au-dessus (voir [`chrome_left`]).
            if !pill_row {
                ui.add_space(CHROME_RESERVE);
            }
            // Carré "+"/"−"/"Options"/"Détails" (voir doc de module, refonte 2026-09-08), descendu
            // de deux hauteurs qui s'additionnent :
            //
            // - la barre de défilement, quand la bande déborde : elle occupe la tête de la zone
            //   (`design::ScrollArea::bar_before`), et le carré doit rester à hauteur des TUILES,
            //   pas de la barre. Zéro quand la bande tient entière — la barre ne prend alors
            //   aucune place ;
            // - le CENTRAGE sur la tuile ([`control_row_centering`]).
            let clicks = ui
                .vertical(|ui| {
                    ui.add_space(
                        strip_scroll_area().space_before(ui) + control_row_centering(layout),
                    );
                    control_button_row(ui, shortcuts, layout, selection.is_open(), orientation)
                })
                .inner;
            open_watchlist = clicks.add;
            open_options = clicks.options;
            open_history = clicks.details;
            bascule_mode = clicks.remove;
            control_rect = clicks.rect;
            ui.add_space(TILE_GAP);

            let strip = strip_scroll_area().show_output(ui, |ui| {
                ui.horizontal(|ui| {
                    paint_entry_tiles(
                        ui,
                        &mut deps,
                        entries,
                        selection,
                        completions,
                        now,
                        side,
                        &mut harvest,
                    );
                });
            });
            strip_rect = strip.inner_rect;
        });
        // La pastille se centre sur la rangée des tuiles, sous la barre de défilement quand elle
        // est là — au même niveau que le carré de contrôle. En rangée, `chrome_pill` la pose
        // lui-même sur la rangée des boutons.
        pill_origin = ui.max_rect().min + egui::vec2(0.0, strip_scroll_area().space_before(ui));
    }
    let TileHarvest {
        tiles_rect,
        gerbes,
        bascule_tuile,
        deplacement,
        edit_counter,
    } = harvest;
    let TileDeps {
        icons,
        catalog,
        remote_icons,
        remote_icon_textures,
    } = deps;

    // **Les deux gestes du mode, appliqués une fois la bande peinte.**
    if let Some(cle) = bascule_tuile {
        selection.toggle(cle);
    }
    if bascule_mode {
        selection.toggle_mode();
    }

    // Le bouton de suppression groupée — sous la bande, centré sur les tuiles VISIBLES. La
    // `ScrollArea` donne les deux morceaux : l'union des tuiles peintes, et sa propre fenêtre
    // visible (`inner_rect`) quand la rangée déborde.
    let mut edit = None;
    if selection.is_open() {
        if let Some(tuiles) = tiles_rect {
            let visible = tuiles.intersect(strip_rect);
            if bulk_button_row(ui, selection, entries.len(), visible) {
                let restantes: Vec<WatchlistEntry> = if selection.picked.is_empty() {
                    // Aucune coche : « Supprimer tout » — la règle du web, voir `bulk_select::bulk_label`.
                    Vec::new()
                } else {
                    entries
                        .iter()
                        .filter(|entry| {
                            !selection.contains(&crate::panels::suivi_tab::entry_key(entry))
                        })
                        .cloned()
                        .collect()
                };
                edit = Some(WatchlistEdit {
                    reason: WatchlistEditReason::BulkRemove,
                    definitions: restantes,
                });
                selection.close();
            }
        }
    }

    // **Le déplacement part avec la liste entière**, comme le retrait : le panneau ne réordonne
    // rien lui-même, il dit à l'hôte ce que la liste devrait être. Les compteurs partis avec elle
    // sont ignorés côté moteur (`WatchlistState::apply_definitions`) — une tuile déplacée pendant
    // qu'on ramasse ne remet donc aucun compteur en arrière.
    if let Some((depuis, vers)) = deplacement {
        let mut definitions = entries.to_vec();
        crate::panels::tile_reorder::reorder(&mut definitions, depuis, vers);
        edit = Some(WatchlistEdit {
            reason: WatchlistEditReason::Reorder,
            definitions,
        });
    }

    // **Les gerbes de confettis des tuiles qui célèbrent**, une fois la bande peinte et hors de sa
    // zone défilante — voir `completion_burst`.
    for (centre, elapsed) in gerbes {
        completion_burst(ui, centre, elapsed);
    }

    // La pastille de la poignée, une fois tout le reste déclaré : elle ne recouvre rien (sa place
    // est gardée), et sa zone de survol est le bandeau entier tel qu'il vient d'être peint.
    let band = ui.min_rect();
    let pill = chrome_pill(ui, pill_origin, band, chrome, control_rect, pill_row);

    ui.add_space(6.0);

    let toast = toast.filter(|t| t.hide_at.is_none_or(|hide_at| hide_at > now));
    let (close_toast, whisper_to) = match toast {
        // **Vertical, le toast s'ouvre sur le côté** (2026-09-28), dans la réserve que l'hôte
        // ajoute à la fenêtre le temps qu'il s'affiche (`watchlist_placement::Expansion`) : sous
        // une colonne de 80 px, la carte n'aurait pas la place d'être lue. Le toast se peint donc
        // dans ce qui reste de la fenêtre à côté de la colonne, depuis son haut.
        Some(toast) if chrome.vertical => {
            let screen = ui.ctx().content_rect();
            let area = match chrome.side {
                crate::watchlist_placement::Side::Right => {
                    egui::Rect::from_min_max(egui::pos2(band.max.x, screen.min.y), screen.max)
                }
                crate::watchlist_placement::Side::Left => {
                    egui::Rect::from_min_max(screen.min, egui::pos2(band.min.x, screen.max.y))
                }
            };
            let mut side_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(area)
                    .layout(egui::Layout::top_down(egui::Align::Center)),
            );
            side_ui.set_clip_rect(area);
            let click = toast_card(
                &mut side_ui,
                icons,
                catalog,
                remote_icons,
                remote_icon_textures,
                toast,
                now,
            );
            (click.close, click.whisper_to)
        }
        Some(toast) => {
            let click = toast_card(
                ui,
                icons,
                catalog,
                remote_icons,
                remote_icon_textures,
                toast,
                now,
            );
            (click.close, click.whisper_to)
        }
        None => (false, None),
    };

    WatchlistOutcome {
        close_toast,
        whisper_to,
        open_watchlist,
        open_options,
        open_history,
        edit,
        edit_counter,
        drag: pill.drag,
        toggle_orientation: pill.toggle_orientation,
        restore_requested: pill.restore_requested,
    }
}

/// Les dépendances de rendu d'une tuile — [`WatchlistAssets`] sans les raccourcis, prêtées à
/// [`paint_entry_tiles`] par les deux orientations.
struct TileDeps<'a> {
    icons: &'a UiIcons,
    catalog: &'a CatalogIndex,
    remote_icons: &'a RemoteIconStore,
    remote_icon_textures: &'a mut RemoteIconTextures,
}

/// Ce que les tuiles récoltent pendant qu'elles se peignent, appliqué une fois la bande peinte
/// (voir [`show`]).
#[derive(Default)]
struct TileHarvest {
    /// Union des tuiles peintes — le bouton de suppression se centre dessus, pas sur la fenêtre
    /// (voir `bulk_button_row`).
    tiles_rect: Option<egui::Rect>,
    /// Les gerbes de confettis des tuiles qui célèbrent — peintes après la `ScrollArea` :
    /// `(centre de la tuile, secondes écoulées)`.
    gerbes: Vec<(egui::Pos2, f32)>,
    /// La tuile cochée ou décochée cette frame.
    bascule_tuile: Option<String>,
    /// Le glisser-déposer : le rang pris et le rang visé, lus à la frame du dépôt.
    deplacement: Option<(usize, usize)>,
    /// Le crayon d'une tuile — l'entrée, pour l'hôte.
    edit_counter: Option<WatchlistEntry>,
}

/// Les tuiles du bandeau, l'une après l'autre dans le sens du `Ui` reçu — de gauche à droite
/// couché, de haut en bas dressé : `add_space` suit la direction de la mise en page, le même
/// écart [`TILE_GAP`] sépare deux tuiles dans les deux cas.
#[allow(clippy::too_many_arguments)]
fn paint_entry_tiles(
    ui: &mut egui::Ui,
    deps: &mut TileDeps<'_>,
    entries: &[WatchlistEntry],
    selection: &WatchlistSelection,
    completions: &WatchlistCompletions,
    now: std::time::Instant,
    side: design::TooltipSide,
    harvest: &mut TileHarvest,
) {
    for (i, entry) in entries.iter().enumerate() {
        if i > 0 {
            ui.add_space(TILE_GAP);
        }
        let cle = crate::panels::suivi_tab::entry_key(entry);
        let celebration = completions.elapsed(&cle, now);
        let tuile = entry_tile(
            ui,
            deps.icons,
            deps.catalog,
            deps.remote_icons,
            deps.remote_icon_textures,
            entry,
            TileState {
                side,
                index: i,
                selection: selection.is_open().then(|| selection.contains(&cle)),
                completion: celebration,
            },
        );
        harvest.tiles_rect = Some(match harvest.tiles_rect {
            Some(deja) => deja.union(tuile.response.rect),
            None => tuile.response.rect,
        });
        // **La gerbe se peint plus tard, hors de la zone défilante** : ses confettis partent
        // jusqu'à une tuile et demie autour du centre, et seraient tranchés net par le clip de la
        // bande. On ne retient ici que d'où elle part et depuis quand.
        if let Some(elapsed) = celebration {
            harvest.gerbes.push((tuile.response.rect.center(), elapsed));
        }
        // **Le clic coche, il ne supprime pas.** Hors sélection, le geste de la tuile est de se
        // déplacer (voir `entry_tile`) ; elle ne gagne le clic que le temps du mode.
        if selection.is_open() && tuile.response.clicked() {
            harvest.bascule_tuile = Some(cle);
        }
        if let Some(depuis) = tuile.reorder.dropped {
            harvest.deplacement = Some((depuis, i));
        }
        if tuile.edit_requested {
            harvest.edit_counter = Some(entry.clone());
        }
    }
}

/// Ce que la pastille de la poignée a récolté cette frame — remonté tel quel par
/// [`WatchlistOutcome`].
#[derive(Debug, Clone, Copy, Default)]
struct PillOutcome {
    drag: crate::panels::drag::PanelDrag,
    toggle_orientation: bool,
    restore_requested: bool,
}

/// **La pastille de la poignée du bandeau** (2026-09-28, demande utilisateur, voir la doc de
/// module) : l'icône d'orientation, la poignée, et le replacement une fois le bandeau déplacé —
/// en colonne à gauche du bandeau couché, en rangée au-dessus du bandeau dressé, « toujours au
/// même endroit ».
///
/// ## Seulement au survol
///
/// Comme les pastilles du Récap et du Combat : pointeur posé sur le bandeau ou sur elle —
/// **ou poignée tenue**, sans quoi la pastille disparaîtrait sous la main le temps d'une frame
/// où la fenêtre n'a pas encore rattrapé le curseur. En clic-traversant, la fenêtre ne reçoit
/// aucun pointeur : la pastille n'y apparaît jamais, et on ne pourrait pas la cliquer non plus.
///
/// ## La poignée, et elle seule, déplace le bandeau
///
/// Les tuiles se prennent déjà à la souris pour se réordonner (`panels::tile_reorder`) : le fond
/// du bandeau ne peut pas aussi le déplacer, comme celui du Récap. La poignée est le glyphe
/// `Grid` — la grille de points du « ça se prend » — et le curseur y devient la croix fléchée,
/// « la croix de drag and drop » demandée, au survol comme pendant le geste.
fn chrome_pill(
    ui: &mut egui::Ui,
    origin: egui::Pos2,
    band: egui::Rect,
    chrome: WatchlistChrome,
    controls: egui::Rect,
    row: bool,
) -> PillOutcome {
    let glyphs = 2 + usize::from(chrome.moved);
    let span =
        glyphs as f32 * CHROME_ICON_SIZE + (glyphs - 1) as f32 * CHROME_GAP + 2.0 * CHROME_PADDING;
    // Couchée au-dessus du bandeau dressé ; couchée et centrée sur la rangée de boutons du
    // bandeau couché, au-dessus — dessous quand il est collé au bas du jeu ; dressée à gauche du
    // carré sinon.
    let lying = chrome.vertical || row;
    let pill = if row {
        let y = if chrome.flipped {
            controls.max.y + CHROME_MARGIN
        } else {
            controls.min.y - CHROME_MARGIN - CHROME_THICKNESS
        };
        egui::Rect::from_min_size(
            egui::pos2(controls.center().x - span / 2.0, y),
            egui::vec2(span, CHROME_THICKNESS),
        )
    } else if lying {
        egui::Rect::from_min_size(origin, egui::vec2(span, CHROME_THICKNESS))
    } else {
        // Centrée sur la rangée des tuiles, de la hauteur d'une case.
        egui::Rect::from_min_size(
            origin + egui::vec2(0.0, ((TILE_SIZE - span) / 2.0).max(0.0)),
            egui::vec2(CHROME_THICKNESS, span),
        )
    };
    let grip_id = ui.id().with("suivi-poignee");
    // `latest_pos` et non `hover_pos` : la position brute du pointeur tant qu'il est dans la
    // fenêtre, sans la notion de couche — une infobulle ouverte au-dessus d'un glyphe ne doit pas
    // faire disparaître la pastille (même choix que `panels::recap::paint_actions_row`).
    let hovered = ui
        .input(|i| i.pointer.latest_pos())
        .is_some_and(|pos| band.union(pill).contains(pos))
        || ui.ctx().is_being_dragged(grip_id);
    // Maintenue un instant après le départ du pointeur : voir `panels::hover_reveal`.
    if !crate::panels::hover_reveal::reveal(ui.ctx(), grip_id.with("survol"), hovered) {
        return PillOutcome::default();
    }
    let ds = design::DesignSystem::get(ui.ctx());
    ui.painter()
        .rect_filled(pill, PANEL_BACKDROP_ROUNDING, PANEL_BACKDROP_FILL);
    let slot = |index: usize| {
        let offset = index as f32 * (CHROME_ICON_SIZE + CHROME_GAP);
        let (dx, dy) = if lying { (offset, 0.0) } else { (0.0, offset) };
        egui::Rect::from_min_size(
            pill.min + egui::vec2(CHROME_PADDING + dx, CHROME_PADDING + dy),
            egui::Vec2::splat(CHROME_ICON_SIZE),
        )
    };
    // **Les infobulles s'ouvrent là où s'ouvrent celles des quatre boutons de contrôle**
    // (demande utilisateur 2026-09-28 : accrochées à son glyphe, celle de la pastille couchée
    // tombait sur le glyphe suivant et sur la tuile, « extrêmement dure à lire ») : accrochées au
    // bloc des boutons, du même côté — sous lui à l'horizontale, vers le centre du jeu à la
    // verticale. Le survol reste celui du glyphe (voir `design::Tooltip::anchor`).
    //
    // En rangée, toutes — les quatre boutons comme les trois glyphes — s'ouvrent exactement au
    // même endroit : centrées sous la rangée (au-dessus quand elle est collée au bas du jeu),
    // glissées le long du bord de la fenêtre plutôt que réalignées (`design::Tooltip::slide`).
    let side = chrome.tooltip_side();
    let tip = |response: &egui::Response, text: &str| {
        let mut infobulle = design::tooltip(response).side(side);
        if controls.is_positive() {
            infobulle = infobulle.anchor(controls);
        }
        if row {
            infobulle = infobulle.slide();
        }
        infobulle.text(text);
    };

    let (orientation_tip, rotated) = if chrome.vertical {
        ("Passer à l'horizontale", true)
    } else {
        ("Passer à la verticale", false)
    };
    let orientation = ui.interact(
        slot(0),
        ui.id().with("suivi-orientation"),
        egui::Sense::click(),
    );
    paint_pill_glyph(
        ui,
        &ds,
        slot(0),
        DsIcon::Sort,
        rotated,
        orientation.hovered(),
    );
    let orientation = orientation.on_hover_cursor(egui::CursorIcon::PointingHand);
    tip(&orientation, orientation_tip);

    let grip = ui.interact(slot(1), grip_id, egui::Sense::drag());
    let drag = match crate::panels::drag::from_response(ui, &grip) {
        // Le point de saisie depuis le coin du CONTENU : c'est lui que l'hôte place, la fenêtre
        // de base du bandeau (voir [`WatchlistOutcome::drag`]).
        crate::panels::drag::PanelDrag::Started(pos) => {
            crate::panels::drag::PanelDrag::Started((pos - ui.max_rect().min).to_pos2())
        }
        other => other,
    };
    // La croix fléchée plutôt que la main de `panels::drag::from_response` : c'est le curseur
    // demandé, et celui des tuiles qui se déplacent (`panels::tile_reorder`).
    if grip.hovered() || grip.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
    }
    paint_pill_glyph(
        ui,
        &ds,
        slot(1),
        DsIcon::Grid,
        false,
        grip.hovered() || grip.dragged(),
    );
    if !grip.dragged() {
        tip(&grip, "Déplacer le suivi");
    }

    let restore_requested = chrome.moved && {
        let restore = ui.interact(
            slot(2),
            ui.id().with("suivi-replacer"),
            egui::Sense::click(),
        );
        paint_pill_glyph(ui, &ds, slot(2), DsIcon::Undo, false, restore.hovered());
        let restore = restore.on_hover_cursor(egui::CursorIcon::PointingHand);
        tip(&restore, "Replacer à l'emplacement d'origine");
        restore.clicked()
    };

    PillOutcome {
        drag,
        toggle_orientation: orientation.clicked(),
        restore_requested,
    }
}

/// Un glyphe de la pastille : blanc au repos, or au survol — les teintes des glyphes-commandes
/// du Récap. `rotated` couche le glyphe d'un quart de tour : l'icône d'orientation montre les
/// flèches dans le sens où le bandeau PASSERA (↕ couché, ↔ dressé).
fn paint_pill_glyph(
    ui: &egui::Ui,
    ds: &design::DesignSystem,
    slot: egui::Rect,
    icon: DsIcon,
    rotated: bool,
    hovered: bool,
) {
    let tint = if hovered {
        design::tokens::ICON_TINT_HOVER
    } else {
        TEXT_BRIGHT
    };
    let native = ds.icon_native_size(icon);
    let fitted = crate::design::components::icon_button::glyph_fit(
        if rotated {
            egui::vec2(native.y, native.x)
        } else {
            native
        },
        CHROME_ICON_SIZE,
    );
    let rect = egui::Rect::from_center_size(slot.center(), fitted);
    if rotated {
        // Le glyphe est peint debout dans un rectangle aux côtés intervertis, puis tourné d'un
        // quart de tour autour de son centre : il remplit alors `rect`.
        let upright =
            egui::Rect::from_center_size(rect.center(), egui::vec2(rect.height(), rect.width()));
        let mut mesh = egui::Mesh::with_texture(ds.icon(icon).id());
        mesh.add_rect_with_uv(
            upright,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            tint,
        );
        mesh.rotate(
            egui::emath::Rot2::from_angle(std::f32::consts::FRAC_PI_2),
            rect.center(),
        );
        ui.painter().add(egui::Shape::mesh(mesh));
    } else {
        ds.paint_icon(ui.painter(), rect, icon, tint);
    }
}

/// La bande du bouton de suppression groupée, sous les tuiles. Renvoie `true` à la frame où il est
/// cliqué — le panneau ne supprime rien lui-même (voir [`WatchlistOutcome::edit`]).
///
/// **Centré sur `tuiles`, pas sur la fenêtre**, et c'est une demande explicite (2026-09-13) : la
/// fenêtre porte aussi le carré de contrôle et ses deux réserves d'infobulle, qui la déséquilibrent
/// vers la gauche. Un bouton centré sur elle tombe visiblement à côté de la rangée qu'il commande.
/// `tuiles` est déjà l'intersection de la rangée avec la partie visible de la `ScrollArea` : quand
/// la bande défile, le bouton suit ce qu'on voit.
fn bulk_button_row(
    ui: &mut egui::Ui,
    selection: &WatchlistSelection,
    total: usize,
    tuiles: egui::Rect,
) -> bool {
    ui.add_space(BULK_BUTTON_GAP);
    let row = ui
        .allocate_exact_size(
            egui::vec2(ui.available_width(), BULK_BUTTON_HEIGHT),
            egui::Sense::hover(),
        )
        .0;
    let largeur = BULK_BUTTON_MIN_WIDTH.min(row.width());
    let rect = egui::Rect::from_center_size(
        egui::pos2(tuiles.center().x, row.center().y),
        egui::vec2(largeur, BULK_BUTTON_HEIGHT),
    );
    ui.put(
        rect,
        design::button(crate::panels::bulk_select::bulk_label(
            selection.picked.len(),
            total,
        ))
        .variant(design::ButtonVariant::Danger)
        .size(design::ButtonSize::Height(BULK_BUTTON_HEIGHT))
        .min_width(largeur)
        .tooltip("Retire les tuiles cochées du suivi")
        .log_name("suivi.bandeau.supprimer-groupe"),
    )
    .clicked()
}

/// Ce que `show` a produit CETTE frame — voir sa doc pour pourquoi un simple `bool` (juste
/// `close_toast`, avant le 2026-09-08) ne suffit plus.
#[derive(Debug, Clone, Default)]
pub struct WatchlistOutcome {
    pub close_toast: bool,
    /// Auteur du message de chat de la carte qu'on vient de cliquer : l'hôte prépare la réponse
    /// en privé (`chat_command::send_whisper`). `None` le reste du temps.
    pub whisper_to: Option<String>,
    /// `true` à la frame où "+" vient d'être cliqué : l'appelant ouvre la modale Options sur
    /// l'onglet « Suivi » — c'est l'écran où ce bouton mène, depuis le 2026-09-13.
    pub open_watchlist: bool,
    /// `true` à la frame où "Options" vient d'être cliqué : l'appelant ouvre la modale Options sur
    /// l'onglet « Paramètres ».
    pub open_options: bool,
    /// `true` à la frame où "Détails" vient d'être cliqué : l'appelant ouvre la fenêtre
    /// d'historique (le site jusqu'au 2026-11-28). Le
    /// panneau ne l'ouvre PAS lui-même — voir `control_button_row`.
    pub open_history: bool,
    /// **Ce que le bandeau demande d'écrire**, à la frame où le geste est fait — `None` le reste
    /// du temps. Voir [`WatchlistEdit`].
    pub edit: Option<WatchlistEdit>,
    /// **L'entrée dont le crayon vient d'être cliqué** (2026-10-05 ; le bouton de
    /// réinitialisation du 2026-09-18 avant lui) — `None` le reste du temps. Le bandeau n'écrit
    /// rien lui-même : l'hôte ouvre la modale d'édition
    /// (`OverlayKind::ResetConfirm(ResetTarget::WatchlistCounter)`, `panels::counter_edit`) et, sur
    /// « Valider » avec une valeur changée, envoie `EngineCommand::SetWatchlistCounter`. L'entrée
    /// entière plutôt qu'une clé : la modale montre l'élément et part de son compteur, et le moteur
    /// veut son nom et son genre.
    pub edit_counter: Option<WatchlistEntry>,
    /// **Le geste de la poignée** (2026-09-28) — `PanelDrag::Started` porte le point de saisie
    /// depuis le coin haut-gauche du CONTENU du bandeau, c'est-à-dire de sa fenêtre de base :
    /// l'hôte pose la fenêtre sous le curseur et persiste la position au relâchement
    /// (`watchlist_placement`).
    pub drag: crate::panels::drag::PanelDrag,
    /// L'icône d'orientation vient d'être cliquée : l'hôte couche ou dresse le bandeau et l'écrit
    /// dans la config (`config::OverlayConfig::watchlist_vertical`).
    pub toggle_orientation: bool,
    /// Le glyphe de replacement vient d'être cliqué : l'hôte ouvre la confirmation
    /// `OverlayKind::ResetConfirm(ResetTarget::WatchlistPosition)`.
    pub restore_requested: bool,
}

/// Une écriture demandée par le bandeau, et le geste qui l'a produite.
///
/// **Une seule sortie pour les deux gestes** qui touchent aux définitions — le retrait groupé et le
/// réordonnancement : les deux partent par `EngineCommand::SetWatchlistDefinitions`, avec la liste
/// entière, le même chemin que la validation de l'onglet « Suivi » (le moteur garde ses compteurs
/// et réplique au compte). Deux champs auraient dupliqué ce chemin chez les deux hôtes.
///
/// La liste entière plutôt que le geste à rejouer : c'est ce que la commande attend, et c'est aussi
/// ce qui garde le panneau en LECTURE SEULE sur les entrées (voir `overlay_engine::watchlist`) — il
/// dit ce que la liste devrait être, il ne l'applique pas.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchlistEdit {
    /// Le geste, pour le journal de l'hôte (§15 du plan) : « suppression groupée » et
    /// « réordonnancement » ne se lisent pas de la même façon dans `overlay-ui.<date>.log`, et la
    /// liste seule ne permet pas de les distinguer.
    pub reason: WatchlistEditReason,
    /// La liste complète telle qu'elle devrait être. `Some(vec![])` — tout retiré — est une demande
    /// valide, ce n'est pas la même chose que `None`.
    pub definitions: Vec<WatchlistEntry>,
}

/// Voir [`WatchlistEdit::reason`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchlistEditReason {
    /// Le bouton « Supprimer » du mode sélection.
    BulkRemove,
    /// Une tuile déplacée au glisser-déposer.
    Reorder,
}

impl WatchlistEditReason {
    /// Libellé de journal — français, comme le reste des lignes du bandeau.
    pub fn label(self) -> &'static str {
        match self {
            Self::BulkRemove => "suppression groupée",
            Self::Reorder => "réordonnancement",
        }
    }
}

/// Marge entre la poignée de la bande et le bord de la zone défilante — 14 px dans le jeu
/// (`design::tokens::SCROLLBAR_OUTER_MARGIN`, l'écart poignée → bord du PANNEAU de la modale
/// Options), ramenés à 2 px ici : le bandeau n'a pas de panneau, il flotte sur le jeu, et ces
/// 12 px de plus ne feraient qu'allonger une fenêtre qu'on vient au contraire de raccourcir
/// (retour utilisateur 2026-09-13, voir `render_content::WATCHLIST_TOOLTIP_RESERVE`). La réserve
/// totale tombe ainsi à 2 + 6 + 6 = 14 px, exactement l'air que
/// `ScrollArea::min_scrolled_height` réservait déjà à la barre flottante d'avant.
///
/// **Ces 2 px sont désormais AU-DESSUS de la barre**, qui est passée en tête de la bande le soir
/// du même jour (voir [`strip_scroll_area`]) : « il faut laisser un ou deux pixels au-dessus de la
/// barre de scroll seulement, pas besoin de mettre plus d'écart ». La marge interne haute de la
/// fenêtre Suivi est tombée à 0 dans le même mouvement — sans quoi ils s'ajouteraient à ces 2 px
/// (`render_content::paint_content`).
const STRIP_SCROLLBAR_OUTER_MARGIN: f32 = 2.0;

/// La zone défilante des tuiles — **la barre de défilement du JEU** (`design::scroll_area`),
/// couchée à l'horizontale (`design::ScrollAxis::Horizontal`).
///
/// Elle remplace `ScrollStyle::thin()` d'egui (barre flottante, fine au repos, qui S'ÉLARGIT au
/// survol) le 2026-09-13, sur retour utilisateur explicite : « je ne veux pas que le scroll
/// s'agrandisse lorsque l'utilisateur passe sa souris dessus [...] sans la souris dessus il est
/// trop petit, et quand on passe la souris dessus il est trop grand [...] il est à moitié
/// translucide, à moitié machin, ce n'est pas beau », et la solution est venue avec la demande :
/// « utiliser le scroll qui est déjà utilisé pour la modale dans l'onglet raccourcis [...] gris
/// quand l'utilisateur n'a pas sa souris dessus et doré quand il passe sa souris dessus, c'est
/// mieux dans l'ADN du jeu ». C'est mot pour mot ce que `design::scroll_area` peint déjà pour la
/// fenêtre Options : 6 px d'épaisseur CONSTANTE, pas de rail, `#515356` au repos, `#c1ad83` au
/// survol et au glissé — les deux teintes relevées sur `scrollbar-inactive.png`/
/// `scrollbar-active.png`. Une seule chose est propre au bandeau, sa marge extérieure (voir
/// [`STRIP_SCROLLBAR_OUTER_MARGIN`]).
///
/// `auto_shrink` reste FAUX sur l'axe qui défile (le défaut) : la zone occupe toute la largeur que
/// la rangée lui laisse, et c'est ce qui lui fait voir un débordement — donc peindre une barre —
/// quand la fenêtre est plafonnée (`main.rs::WATCHLIST_WIDTH_FRACTION`). Aucune bande morte pour
/// autant quand les tuiles sont peu nombreuses : la fenêtre Suivi est elle-même dimensionnée pile
/// sur son contenu (`content_width`), il n'y a alors rien à occuper au-delà.
fn strip_scroll_area() -> design::ScrollArea {
    design::scroll_area("watchlist-strip")
        .axis(design::ScrollAxis::Horizontal)
        .outer_margin(STRIP_SCROLLBAR_OUTER_MARGIN)
        .bar_before(true)
}

/// Réglages de `Style` que la bande impose à tout son `Ui` — ce qui reste de l'ancien
/// `style_thin_scrollbar` (2026-09-02) une fois la barre de défilement partie chez
/// `design::scroll_area` (voir [`strip_scroll_area`]) : la molette et l'espacement automatique
/// d'egui, deux réglages qui n'ont jamais eu de rapport avec l'apparence de la barre.
fn style_strip(style: &mut egui::Style) {
    // « La molette n'est pas prise en compte » (retour utilisateur 2026-09-02) : par défaut, egui
    // ne route la molette (verticale) vers une zone de défilement HORIZONTALE que si l'utilisateur
    // maintient Maj — `always_scroll_the_only_direction` lève cette exigence quand une seule
    // direction est activée (notre cas). `design::scroll_area` le pose déjà pour sa propre zone ;
    // il reste ici pour que la molette prenne AUSSI au survol du carré de contrôle, qui n'est plus
    // dedans depuis que les boutons ne défilent plus.
    style.always_scroll_the_only_direction = true;
    // Élimine l'espacement AUTOMATIQUE qu'`egui` insère entre deux éléments d'un même
    // `ui.horizontal` (`spacing.item_spacing`, par défaut ~8px) — sans ça, chaque `add_space`
    // explicite de `TILE_GAP` s'additionne à cet espacement caché, et `content_width` (dont
    // `main.rs` dépend pour dimensionner la fenêtre) sous-estime la largeur réellement occupée :
    // c'est la cause du décalage constaté par l'utilisateur (« il manque littéralement un
    // objet » — la dernière tuile débordait hors de la fenêtre, trop étroite de quelques dizaines
    // de pixels). `TILE_GAP` reste la SEULE source d'espacement horizontal après ce réglage.
    style.spacing.item_spacing.x = 0.0;
}

/// Multiplie le canal alpha de `color` par `factor` (`0.0..=1.0`) — sert au fondu d'entrée du
/// toast (voir `POP_DURATION`) et au fondu de sortie de chaque confetti (voir `toast_card`),
/// appliqué uniformément à tous les éléments peints (fond, bordure, texte, icône).
fn with_alpha(color: egui::Color32, factor: f32) -> egui::Color32 {
    let a = (color.a() as f32 * factor.clamp(0.0, 1.0)).round() as u8;
    egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
}

/// Les 4 coins d'un carré de côté `2*half` centré sur `center`, tournés de `angle` radians —
/// `epaint` n'a pas de primitive « rectangle tourné », un confetti (`toast_card`) se peint donc
/// comme un polygone convexe à 4 points calculés à la main.
fn rotated_square(center: egui::Pos2, half: f32, angle: f32) -> [egui::Pos2; 4] {
    let (sin, cos) = angle.sin_cos();
    [
        egui::vec2(-half, -half),
        egui::vec2(half, -half),
        egui::vec2(half, half),
        egui::vec2(-half, half),
    ]
    .map(|c| center + egui::vec2(c.x * cos - c.y * sin, c.x * sin + c.y * cos))
}

/// Le titre et le nom de la carte de ramassage/décompte. Partagé par la peinture
/// ([`toast_card`]) et la mesure ([`toast_extent`]), comme [`chat_card_galleys`].
fn loot_card_galleys(
    ctx: &egui::Context,
    toast: &WatchlistToast,
) -> (std::sync::Arc<egui::Galley>, std::sync::Arc<egui::Galley>) {
    let title = match &toast.reason {
        WatchlistToastReason::Countdown => "COMPTEUR ÉPUISÉ !",
        WatchlistToastReason::Goal => "OBJECTIF ATTEINT !",
        WatchlistToastReason::Loot { .. } | WatchlistToastReason::Chat { .. } => "OBJET OBTENU !",
    };
    let name_text = match &toast.reason {
        WatchlistToastReason::Loot { quantity } if *quantity > 1 => {
            format!("{} × {quantity}", toast.name)
        }
        _ => toast.name.clone(),
    };
    // Police du design system, et non la proportionnelle par défaut d'egui — une Ubuntu *Light*,
    // plus maigre que tout ce que le jeu écrit. Les corps, eux, ne bougent pas : ce sont des cotes
    // du portage web, pas des mesures du client.
    let title_font = text::label_font(ctx, 11.0);
    let name_font = text::label_font(ctx, 14.0);
    ctx.fonts_mut(|fonts| {
        (
            fonts.layout_no_wrap(title.to_string(), title_font, ACCENT),
            fonts.layout_no_wrap(name_text, name_font, TEXT_BRIGHT),
        )
    })
}

/// Taille du cadre de la carte de ramassage/décompte — au texte, qui ne retourne pas à la ligne.
fn loot_card_size(title: &egui::Galley, name: &egui::Galley) -> egui::Vec2 {
    let text_width = title.size().x.max(name.size().x);
    let text_height = title.size().y + CARD_TEXT_GAP + name.size().y;
    egui::vec2(
        CARD_PAD_LEFT + ICON_SIZE + CARD_ICON_GAP + text_width + CARD_PAD_RIGHT,
        ICON_SIZE.max(text_height) + 2.0 * CARD_PAD_V,
    )
}

/// **La place qu'un toast occupe sous le bandeau** — largeur et hauteur de la zone que l'hôte doit
/// ajouter à la fenêtre Suivi le temps qu'il s'affiche (`watchlist_placement::plan`).
///
/// Jusqu'au 2026-09-28, cette zone était fixe : [`TOAST_LAYER_WIDTH`] × [`TOAST_AREA_HEIGHT`], la
/// couche de confettis de la carte de ramassage. La carte de chat, arrivée ensuite, est pourtant
/// **plus large** ([`CHAT_CARD_WIDTH`], ~490 px) et sa hauteur suit le message : la fenêtre la
/// rognait des deux côtés — cadre, légende du canal et début des lignes coupés (capture
/// utilisateur du 2026-09-28). Un nom d'objet long débordait de même les 320 px. La zone se mesure
/// donc désormais sur la carte réellement peinte, avec les mêmes mises en page
/// ([`chat_card_galleys`], [`loot_card_galleys`]) ; les cotes fixes restent un plancher, celui des
/// confettis.
///
/// Appelée par l'hôte ENTRE deux frames : les polices d'egui n'existent qu'après la première
/// (`Context::fonts` panique avant), d'où le repli sur une estimation tant qu'aucune frame n'a
/// tourné — la largeur de la carte de chat, qui ne dépend pas du texte, y est déjà juste.
pub fn toast_extent(ctx: &egui::Context, toast: &WatchlistToast) -> egui::Vec2 {
    if ctx.cumulative_pass_nr() == 0 {
        let width = match toast.reason {
            WatchlistToastReason::Chat { .. } => CHAT_CARD_WIDTH,
            _ => TOAST_LAYER_WIDTH,
        };
        return egui::vec2(width, TOAST_AREA_HEIGHT);
    }
    measure_toast(ctx, toast)
}

/// Voir [`toast_extent`] — sans la garde des polices, pour l'appel depuis une frame.
fn measure_toast(ctx: &egui::Context, toast: &WatchlistToast) -> egui::Vec2 {
    let card = match &toast.reason {
        WatchlistToastReason::Chat {
            word,
            author,
            message,
            ..
        } => {
            let (word_galley, body_galley) =
                chat_card_galleys(ctx, word, author, message, &|color| color);
            egui::vec2(
                CHAT_CARD_WIDTH,
                chat_card_height(word_galley.size().y + CARD_TEXT_GAP + body_galley.size().y),
            )
        }
        _ => {
            let (title, name) = loot_card_galleys(ctx, toast);
            // L'ombre portée descend de `TOAST_SHADOW_OFFSET` sous le cadre.
            loot_card_size(&title, &name) + egui::vec2(0.0, TOAST_SHADOW_OFFSET)
        }
    };
    // Le haut de la carte, la carte, puis le glissement d'entrée : pendant le fondu, la carte
    // descend jusqu'à `POP_SLIDE` plus bas que sa place finale.
    let height = CONFETTI_TOP_OVERSHOOT + CARD_TOP_GAP + card.y + POP_SLIDE;
    egui::vec2(
        card.x.max(TOAST_LAYER_WIDTH).ceil(),
        height.max(TOAST_AREA_HEIGHT).ceil(),
    )
}

/// Carte d'alerte de ramassage/décompte — miroir visuel de `loot-alert.component.html`/`.css` du
/// dépôt web : icône réelle, titre coloré (`ACCENT`, identique pour les deux `reason` — voir sa
/// doc), nom (+ quantité si > 1), bouton de fermeture, confettis tombants en fond. Contrairement à
/// `LootAlertComponent` (minuterie OU fermeture manuelle, réglage exclusif côté web via
/// `ProfileService.alertManualClose` — pas encore porté ici), les DEUX cohabitent déjà : minuterie
/// fixe (voir `WatchlistToast::hide_at`) ET fermeture au clic (carte entière ou croix), sans que
/// l'utilisateur ait à choisir. Renvoie `true` quand CE clic doit effacer le toast (voir la doc de
/// `show` — seul `main.rs::window_event` peut écrire dans l'`ArcSwap` correspondant).
///
/// `now` : voir la doc de `is_active` — pilote à la fois le fondu d'entrée (`pop_t`/`slide`, via
/// `elapsed`) et la boucle de confettis ci-dessous. Fourni par l'appelant plutôt que lu ici :
/// c'était le seul point de ce panneau encore couplé à l'horloge murale, ce qui aurait rendu deux
/// rendus du même `WatchlistToast` visuellement différents selon l'instant réel d'exécution —
/// incompatible avec un harnais de rendu offscreen déterministe (§17.1 du plan). `toast.confetti`
/// lui n'a jamais posé ce problème : sa dispersion est tirée une fois à la création du toast
/// (`build_confetti`, appelé par `main.rs::spawn_engine_thread`), jamais régénérée ici.
fn toast_card(
    ui: &mut egui::Ui,
    icons: &UiIcons,
    catalog: &CatalogIndex,
    remote_icons: &RemoteIconStore,
    remote_icon_textures: &mut RemoteIconTextures,
    toast: &WatchlistToast,
    now: std::time::Instant,
) -> ToastClick {
    let elapsed = now
        .saturating_duration_since(toast.created_at)
        .as_secs_f32();

    // Entrée en fondu + léger glissement vertical — repli sur ce qu'un painter bas niveau sait
    // exprimer facilement, `egui` n'ayant pas de transformation `scale` de calque comme
    // `@keyframes loot-pop` (CSS).
    let pop_t = (elapsed / POP_DURATION).min(1.0);
    let pop_eased = 1.0 - (1.0 - pop_t) * (1.0 - pop_t); // ease-out quadratique
    let card_alpha = pop_eased;
    let slide = (1.0 - pop_eased) * POP_SLIDE;

    // La carte de chat a son propre gabarit — celui des tuiles de recherche de l'onglet Chat.
    if let WatchlistToastReason::Chat {
        channel,
        word,
        author,
        message,
    } = &toast.reason
    {
        return chat_toast_card(ui, toast, now, *channel, word, author, message);
    }
    let (title_galley, name_galley) = loot_card_galleys(ui.ctx(), toast);
    let text_height = title_galley.size().y + CARD_TEXT_GAP + name_galley.size().y;
    let egui::Vec2 {
        x: card_width,
        y: card_height,
    } = loot_card_size(&title_galley, &name_galley);

    let center_x = ui.max_rect().center().x;
    let confetti_top = ui.cursor().top() + slide;
    let card_top = confetti_top + CONFETTI_TOP_OVERSHOOT + CARD_TOP_GAP;
    let card_rect = egui::Rect::from_min_size(
        egui::pos2(center_x - card_width / 2.0, card_top),
        egui::vec2(card_width, card_height),
    );

    // Zone de clic AVANT la peinture, même motif que `entry_tile` — la carte ENTIÈRE ferme le
    // toast, pas seulement sa croix (demande utilisateur explicite).
    let card_response = ui
        .interact(
            card_rect,
            ui.id().with(("loot-alert-card", toast.name.as_str())),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);

    // --- Confettis (peints AVANT la carte pour rester visuellement derrière elle) ---
    let layer_left = center_x - TOAST_LAYER_WIDTH / 2.0;
    for piece in &toast.confetti {
        if elapsed < piece.delay {
            continue; // pas encore démarré, miroir de `animation-delay`
        }
        let local = (elapsed - piece.delay) % piece.duration; // boucle, miroir de `infinite`
        let t = (local / piece.duration).clamp(0.0, 1.0);
        let eased = t * t; // approximation de la temporisation CSS `ease-in`
        let alpha = (1.0 - eased) * card_alpha; // rejoint le fondu d'entrée de la carte
        if alpha <= 0.01 {
            continue;
        }
        let x = layer_left + piece.left_frac * TOAST_LAYER_WIDTH;
        let y = confetti_top + eased * CONFETTI_FALL_HEIGHT;
        let points = rotated_square(
            egui::pos2(x, y),
            CONFETTI_SIZE / 2.0,
            piece.rotation * eased,
        );
        ui.painter().add(egui::Shape::convex_polygon(
            points.to_vec(),
            with_alpha(piece.color, alpha),
            egui::Stroke::NONE,
        ));
    }

    // --- Carte ---
    let painter = ui.painter();
    painter.rect_filled(
        card_rect.translate(egui::vec2(0.0, TOAST_SHADOW_OFFSET)),
        CARD_ROUNDING,
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, (90.0 * card_alpha) as u8),
    ); // ombre portée approximée (`box-shadow`) en une seule passe plutôt qu'un flou multi-passes
    painter.rect_filled(
        card_rect,
        CARD_ROUNDING,
        with_alpha(SURFACE_RAISED, card_alpha),
    );
    painter.rect_stroke(
        card_rect,
        CARD_ROUNDING,
        egui::Stroke::new(CARD_BORDER_WIDTH, with_alpha(ACCENT, card_alpha)),
        egui::StrokeKind::Inside,
    );

    let text_left = {
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(
                card_rect.left() + CARD_PAD_LEFT + ICON_SIZE / 2.0,
                card_rect.center().y,
            ),
            egui::vec2(ICON_SIZE, ICON_SIZE),
        );
        let icon_ref = match toast.kind {
            WatchlistKind::Item => catalog.find_item_icon(&toast.name, toast.catalog_id),
            WatchlistKind::Enemy => catalog.find_monster_icon(&toast.name, toast.catalog_id),
        };
        let remote_texture = icon_ref
            .as_ref()
            .and_then(|icon_ref| remote_icon_textures.resolve(ui.ctx(), remote_icons, icon_ref));
        let icon_tint = egui::Color32::from_white_alpha((255.0 * card_alpha) as u8);
        // Inscrite dans le carré, à son rapport, comme partout ailleurs (`design::fit`) : une
        // bannière de `wakassets/monsterIllustrations` y était étirée jusqu'au 2026-09-17.
        let texture = remote_texture
            .as_ref()
            .unwrap_or(icons.unknown_entity_texture());
        let peint = design::contain_rect(icon_rect, texture.size_vec2());
        egui::Image::new(texture)
            .tint(icon_tint)
            .paint_at(ui, peint);
        icon_rect.right() + CARD_ICON_GAP
    };
    let text_top = card_rect.center().y - text_height / 2.0;
    let painter = ui.painter();
    painter.galley(
        egui::pos2(text_left, text_top),
        title_galley.clone(),
        with_alpha(ACCENT, card_alpha),
    );
    painter.galley(
        egui::pos2(text_left, text_top + title_galley.size().y + CARD_TEXT_GAP),
        name_galley.clone(),
        with_alpha(TEXT_BRIGHT, card_alpha),
    );

    // --- Bouton de fermeture (coin haut-droit, miroir de `loot-alert-close`) ---
    let close_rect = egui::Rect::from_min_size(
        egui::pos2(
            card_rect.right() - CLOSE_BTN_MARGIN - CLOSE_BTN_SIZE,
            card_rect.top() + CLOSE_BTN_MARGIN,
        ),
        egui::vec2(CLOSE_BTN_SIZE, CLOSE_BTN_SIZE),
    );
    let close_response = ui
        .interact(
            close_rect,
            ui.id().with(("loot-alert-close", toast.name.as_str())),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let (close_bg, close_glyph) = if close_response.hovered() {
        (TINT_STRONG, TEXT_BRIGHT)
    } else {
        (TINT_MEDIUM, TEXT_MUTED)
    };
    let painter = ui.painter();
    painter.rect_filled(
        close_rect,
        CLOSE_BTN_ROUNDING,
        with_alpha(close_bg, card_alpha),
    );
    painter.text(
        close_rect.center(),
        egui::Align2::CENTER_CENTER,
        "×",
        text::label_font(ui.ctx(), 12.0),
        with_alpha(close_glyph, card_alpha),
    );
    // `design::tooltip` plutôt qu'un `on_hover_text` brut (refonte 2026-09-06, design
    // system tooltip) : même fond/texte/écart que le reste de l'UI, voir sa doc — pas de raison
    // qu'un tooltip ponctuel comme celui-ci reste sur le thème par défaut d'egui.
    design::tooltip(&close_response).text("Fermer");

    ToastClick {
        close: card_response.clicked() || close_response.clicked(),
        whisper_to: None,
    }
}

/// Carte d'alerte de chat — **le gabarit des tuiles de recherche de l'onglet Chat**
/// (`design::legend_tile`, demande utilisateur du 2026-09-14) : le cadre des champs du jeu, le
/// canal en légende sur la bordure haute, **à droite** et plus grand que sur les tuiles
/// (`CHAT_CARD_LEGEND_FONT_SIZE`), dans sa couleur ; dedans, le mot trouvé
/// entre guillemets en gris (une couleur de moins : le canal suffit), puis l'auteur en doré — ce
/// qui précède les deux-points — et le message, qui retourne à la ligne au-delà de
/// [`CHAT_CARD_TEXT_MAX_WIDTH`]. Largeur **fixe** ([`CHAT_CARD_WIDTH`]), hauteur au texte. Pas
/// de confettis : c'est un message à lire, pas une célébration. À droite, la bulle de message
/// (`DsIcon::Message`, blanche, cyan et halo au survol) prépare la réponse en privé
/// (`WatchlistOutcome::whisper_to`) ; **la carte elle-même, cliquée, se ferme** — comme les
/// autres cartes, et sans rien écrire dans le jeu. Même fondu d'entrée que `toast_card`, même
/// emplacement.
fn chat_toast_card(
    ui: &mut egui::Ui,
    toast: &WatchlistToast,
    now: std::time::Instant,
    channel: overlay_engine::ChatChannel,
    word: &str,
    author: &str,
    message: &str,
) -> ToastClick {
    let elapsed = now
        .saturating_duration_since(toast.created_at)
        .as_secs_f32();
    let pop_t = (elapsed / POP_DURATION).min(1.0);
    let pop_eased = 1.0 - (1.0 - pop_t) * (1.0 - pop_t);
    let card_alpha = pop_eased;
    let slide = (1.0 - pop_eased) * POP_SLIDE;
    let fade = |color: egui::Color32| with_alpha(color, card_alpha);

    let ctx = ui.ctx().clone();
    let (word_galley, body_galley) = chat_card_galleys(&ctx, word, author, message, &fade);

    let text_height = word_galley.size().y + CARD_TEXT_GAP + body_galley.size().y;
    let card_height = chat_card_height(text_height);

    // Même haut de cadre que la carte de ramassage : la légende, elle, déborde au-dessus.
    let center_x = ui.max_rect().center().x;
    let card_top = ui.cursor().top() + slide + CONFETTI_TOP_OVERSHOOT + CARD_TOP_GAP;
    let frame = egui::Rect::from_min_size(
        egui::pos2(center_x - CHAT_CARD_WIDTH / 2.0, card_top),
        egui::vec2(CHAT_CARD_WIDTH, card_height),
    );
    let allocated = egui::Rect::from_min_max(
        egui::pos2(
            frame.left(),
            frame.top() - design::LegendTile::legend_overshoot_for(ui, CHAT_CARD_LEGEND_FONT_SIZE),
        ),
        frame.max,
    );

    // Zones de clic AVANT la peinture, même motif que `toast_card` : la carte, puis la bulle
    // par-dessus — le second `interact` l'emporte sur le premier là où ils se recouvrent.
    let card_response = ui
        .interact(
            allocated,
            ui.id().with(("chat-alert-card", toast.name.as_str())),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let icon_center = egui::pos2(
        frame.right() - CARD_PAD_LEFT - CHAT_CARD_ICON_SIZE / 2.0,
        frame.center().y,
    );
    let icon_hit =
        egui::Rect::from_center_size(icon_center, egui::Vec2::splat(CHAT_CARD_ICON_HALO * 2.0));
    let icon_response = ui
        .interact(
            icon_hit,
            ui.id().with(("chat-alert-whisper", toast.name.as_str())),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let icon_hovered = icon_response.contains_pointer() && !ui.input(|i| i.pointer.any_down());

    // Pas d'ombre portée, contrairement à `toast_card` : le cadre des champs du jeu n'en a pas,
    // et la bande sombre sous la carte se lisait comme un défaut (retour du 2026-09-14).
    let painter = ui.painter();
    design::LegendTile::paint_frame(
        painter,
        &ctx,
        frame,
        design::FrameLegend {
            text: overlay_engine::channel_label(channel),
            color: design::tokens::chat_channel_color(channel),
            font_size: CHAT_CARD_LEGEND_FONT_SIZE,
            side: design::LegendSide::Right,
            // Sans fond, sur décision utilisateur (2026-09-14) : à 16 px et en couleur, le canal
            // se lit sur la scène ; le pavé sombre derrière lui se voyait davantage.
            backing: None,
        },
        &fade,
    );
    let text_left = frame.left() + CARD_PAD_LEFT;
    let text_top = frame.center().y - text_height / 2.0;
    painter.galley(
        egui::pos2(text_left, text_top),
        word_galley.clone(),
        egui::Color32::WHITE,
    );
    painter.galley(
        egui::pos2(text_left, text_top + word_galley.size().y + CARD_TEXT_GAP),
        body_galley,
        egui::Color32::WHITE,
    );

    // --- La bulle : blanche au repos ; cyan sur un halo cyan au survol, pour dire « ici, une
    // action » (demande utilisateur du 2026-09-14). ---
    let ds = design::DesignSystem::get(&ctx);
    let icon_rect = egui::Rect::from_center_size(
        icon_center,
        design::components::icon_button::glyph_fit(
            ds.icon_native_size(DsIcon::Message),
            CHAT_CARD_ICON_INK,
        ),
    );
    let icon_tint = if icon_hovered {
        painter.circle_filled(
            icon_center,
            CHAT_CARD_ICON_HALO,
            fade(with_alpha(ACCENT, CHAT_CARD_ICON_HALO_ALPHA)),
        );
        ACCENT
    } else {
        egui::Color32::WHITE
    };
    ds.paint_icon(painter, icon_rect, DsIcon::Message, fade(icon_tint));
    // EN DESSOUS : au-dessus de la bulle, il y a le canal en légende — une infobulle par défaut
    // le recouvrait (capture du 2026-09-14).
    design::tooltip(&icon_response)
        .side(design::TooltipSide::Below)
        .text("Répondre en privé");

    let whisper = icon_response.clicked();
    ToastClick {
        close: whisper || card_response.clicked(),
        whisper_to: whisper.then(|| author.to_string()),
    }
}

/// Les deux blocs de texte de la carte de chat — la ligne « Recherche : « … » » et le message —
/// mis en page à [`CHAT_CARD_TEXT_MAX_WIDTH`]. Partagé par la peinture ([`chat_toast_card`]) et la
/// mesure ([`toast_extent`]) : la fenêtre que l'hôte réserve au toast doit être calculée sur les
/// MÊMES lignes que celles qui seront peintes, sans quoi un message qui retourne une fois de plus à
/// la ligne déborde.
fn chat_card_galleys(
    ctx: &egui::Context,
    word: &str,
    author: &str,
    message: &str,
    fade: &dyn Fn(egui::Color32) -> egui::Color32,
) -> (std::sync::Arc<egui::Galley>, std::sync::Arc<egui::Galley>) {
    let wrapped = |max_width: f32| egui::text::LayoutJob {
        wrap: egui::text::TextWrapping {
            max_width,
            ..Default::default()
        },
        ..Default::default()
    };
    // « Recherche : « gelano » » — dans le gris des légendes de tuile, en italique : c'est la
    // même information que sur la tuile, dite en aparté au-dessus du message. Une expression
    // longue retourne à la ligne comme le message.
    let word_galley = {
        let mut job = wrapped(CHAT_CARD_TEXT_MAX_WIDTH);
        job.append(
            &format!("Recherche : « {word} »"),
            0.0,
            egui::text::TextFormat {
                font_id: text::label_font(ctx, CHAT_CARD_WORD_FONT_SIZE),
                color: fade(design::tokens::HEADING_TEXT),
                italics: true,
                ..Default::default()
            },
        );
        ctx.fonts_mut(|fonts| fonts.layout_job(job))
    };
    let body_galley = {
        let mut job = wrapped(CHAT_CARD_TEXT_MAX_WIDTH);
        job.append(
            author,
            0.0,
            egui::text::TextFormat {
                font_id: text::label_strong_font(ctx, 14.0),
                color: fade(design::tokens::TEXT_GOLD),
                ..Default::default()
            },
        );
        job.append(
            &format!(" : {message}"),
            0.0,
            egui::text::TextFormat {
                font_id: text::label_font(ctx, 14.0),
                color: fade(TEXT_BRIGHT),
                ..Default::default()
            },
        );
        ctx.fonts_mut(|fonts| fonts.layout_job(job))
    };

    (word_galley, body_galley)
}

/// Hauteur du cadre de la carte de chat pour une colonne de texte de `text_height`.
fn chat_card_height(text_height: f32) -> f32 {
    text_height.max(CHAT_CARD_ICON_SIZE) + 2.0 * CHAT_CARD_PAD_V
}

/// Ce qu'un clic sur le toast demande — voir `toast_card`.
struct ToastClick {
    close: bool,
    /// Auteur à qui répondre en privé (carte de chat cliquée, hors croix).
    whisper_to: Option<String>,
}

// Les deux enveloppes `show_tooltip_left` / `show_tooltip_right` ont été retirées le 2026-09-11 :
// leur placement et leurs replis sont désormais `design::tooltip` et `design::TooltipSide`, qui
// portent aussi la raison de cet ordre de replis. L'enum local `TooltipSide` (Left/Right, né le
// 2026-09-08 pour que le côté vienne de la COLONNE et non du rôle du bouton) a suivi le 2026-09-13,
// quand la rangée du bandeau vide a eu besoin d'un troisième côté : `design::TooltipSide` dit
// déjà les trois. Ce qui reste ici est ce qui appartient à CE panneau : le carré de contrôle est
// collé au bord gauche de la fenêtre Suivi (quelques pixels de `WATCHLIST_INNER_MARGIN`), une
// infobulle strictement à gauche n'y tiendrait pas — d'où la réserve `CONTROL_TOOLTIP_RESERVE`,
// désormais à DROITE seulement (et `CONTROL_ROW_TOOLTIP_RESERVE` pour la rangée).

/// Carré 2×2 — ou rangée 1×4 du bandeau vide — de boutons, sur un fond translucide (voir doc de
/// module, refontes 2026-09-08 et 2026-09-13) : tous CLIQUABLES (`Sense::click()`) —
/// "Détails"/"Options" depuis leur déplacement depuis `combat::bottom_toolbar`, "+" et "−" depuis
/// le 2026-09-13. Tous peints par `control_button` — même fond que `bottom_toolbar` utilisait déjà
/// ([`PANEL_BACKDROP_FILL`]), marge symétrique de `CONTROL_BUTTON_GAP` sur les quatre côtés ET
/// entre les colonnes/lignes.
///
/// Disposition selon `layout` (les deux données explicitement par l'utilisateur, voir doc de
/// module) :
/// ```text
/// Square (au moins une entrée)   Row (aucune entrée)   RowTrackingOff (Suivi coupé)
/// [+] [−]                        [+] [−] [🔗] [⚙]      [🔗] [⚙]
/// [🔗] [⚙]
/// ```
/// En rangée, "−" est visuellement DÉSACTIVÉ (voir `control_button`, `ControlButtonState`) — rien
/// à supprimer tant qu'aucune entrée n'est suivie ; les trois autres boutons restent toujours
/// activés.
///
/// **Suivi coupé (2026-09-15, retour utilisateur explicite : « lorsque le suivi est désactivé, il
/// faut retirer les boutons "+" et "-" du bandeau »)** : ces deux boutons ne sont plus peints du
/// tout — ni activés, ni grisés — et la rangée se referme sur "Détails"/"Options", seuls boutons
/// dont l'action garde un sens (la fenêtre Options reste le seul moyen de RÉACTIVER le Suivi
/// depuis le jeu). `add`/`remove` de [`ControlRowClicks`] restent donc `false` toute la frame. **Les quatre infobulles s'ouvrent EN DESSOUS** (voir doc de module, refonte du soir du
/// 2026-09-13) : en rangée sous leur bouton, en carré sous le CARRÉ (`anchor`) — sous un bouton du
/// haut, elles recouvriraient celui du bas.
/// Renvoie les clics de CETTE frame — voir [`ControlRowClicks`] et la doc de `show`.
fn control_button_row(
    ui: &mut egui::Ui,
    shortcuts: &ShortcutBindings,
    layout: ControlLayout,
    select_open: bool,
    orientation: ControlOrientation,
) -> ControlRowClicks {
    let watchlist_empty = layout != ControlLayout::Square;
    let vertical = orientation.vertical;
    let row_rect = ui
        .allocate_exact_size(control_block_size(layout, vertical), egui::Sense::hover())
        .0;
    ui.painter()
        .rect_filled(row_rect, PANEL_BACKDROP_ROUNDING, PANEL_BACKDROP_FILL);

    // Le pas d'un bouton au suivant, et les deux placements que `layout` distingue : la seconde
    // ligne du carré est la suite de la rangée. Le côté d'infobulle suit la LIGNE : celle du haut
    // ouvre au-dessus, celle du bas (ou la rangée entière) en dessous.
    let step = CONTROL_BUTTON_SIZE + CONTROL_BUTTON_GAP;
    // **Vertical, la rangée se dresse** (2026-09-28) : le pas d'un bouton au suivant descend au
    // lieu d'avancer. Le carré 2×2, lui, ne change pas.
    let along = if vertical && layout != ControlLayout::Square {
        egui::vec2(0.0, step)
    } else {
        egui::vec2(step, 0.0)
    };
    let add_top_left = row_rect.min + egui::vec2(CONTROL_BUTTON_GAP, CONTROL_BUTTON_GAP);
    let remove_top_left = add_top_left + along;
    let (details_top_left, options_top_left, anchor) = match layout {
        // En carré, les quatre infobulles s'accrochent au CARRÉ, pas à leur bouton : « en dessous
        // de + », c'est « par-dessus Détails ». Ancrées sur le groupe, elles s'ouvrent toutes sous
        // sa dernière ligne (voir `design::Tooltip::anchor`).
        ControlLayout::Square => (
            add_top_left + egui::vec2(0.0, step),
            remove_top_left + egui::vec2(0.0, step),
            Some(row_rect),
        ),
        // En rangée couchée, toutes les infobulles s'ouvrent au MÊME endroit, centrées sous la
        // rangée — celles de la pastille aussi (demande utilisateur 2026-09-28, voir
        // [`chrome_pill`]). Dressée en colonne, chacune reste sur SON bouton.
        ControlLayout::Row => (
            remove_top_left + along,
            remove_top_left + along * 2.0,
            (!vertical).then_some(row_rect),
        ),
        // Suivi coupé : "+"/"−" ne sont pas peints, "Détails" prend la première place de la rangée
        // (voir la doc ci-dessus). Même règle d'infobulle que la rangée complète.
        ControlLayout::RowTrackingOff => (
            add_top_left,
            remove_top_left,
            (!vertical).then_some(row_rect),
        ),
    };
    let slide = !vertical && layout != ControlLayout::Square;

    // Les deux boutons de suivi ne sont peints QUE si la fonctionnalité est active — voir la doc
    // ci-dessus (2026-09-15). `Option` plutôt qu'un état `Disabled` : la demande est de les
    // RETIRER, pas de les griser, et la rangée doit se refermer sur les deux qui restent.
    let paint_tracking_buttons = layout != ControlLayout::RowTrackingOff;

    let add_response = paint_tracking_buttons.then(|| {
        control_button(
            ui,
            add_top_left,
            DsIcon::Plus,
            "watchlist-add",
            &format!(
                "Ajouter ({})",
                shortcuts.label(ShortcutAction::WatchlistAdd)
            ),
            ControlButtonState::Enabled,
            ButtonTip {
                anchor,
                side: orientation.side,
                slide,
            },
        )
    });
    // Le clic est REMONTÉ, comme "Détails"/"Options" — voir doc de module (2026-09-13) : ce
    // bouton ouvrait la modale Options sur l'onglet « Suivi », son seul rôle possible, sans que
    // personne ne lise jamais son clic. `enabled` valait déjà `true` (voir la doc de
    // `control_button`, qui distingue « inerte » de « désactivé » : c'est l'appelant qui ignorait
    // le clic, pas le `Sense` du bouton qui l'empêchait), ce qui a laissé le défaut invisible
    // jusqu'au retour utilisateur.
    let add = add_response.is_some_and(|r| r.clicked());

    // "−" à DROITE de "+" (pas en dessous, contrairement à l'ancienne disposition 1×2 — voir doc de
    // module) : désactivé tant que `watchlist_empty`, infobulle à DROITE (colonne droite).
    //
    // **Branché le 2026-09-13**, après dix jours d'inertie assumée : il ouvre la sélection
    // multiple de la bande, et reste ENFONCÉ tant qu'elle est ouverte — comme un onglet actif, et
    // comme son jumeau de l'onglet « Suivi ». Son infobulle dit alors le geste inverse, puisque
    // c'est ce que le prochain clic fera.
    let remove_response = paint_tracking_buttons.then(|| {
        control_button(
            ui,
            remove_top_left,
            DsIcon::Minus,
            "watchlist-remove",
            &format!(
                "{} ({})",
                if select_open {
                    "Quitter la sélection"
                } else {
                    "Supprimer"
                },
                shortcuts.label(ShortcutAction::WatchlistRemove)
            ),
            match (watchlist_empty, select_open) {
                (true, _) => ControlButtonState::Disabled,
                (false, true) => ControlButtonState::Active,
                (false, false) => ControlButtonState::Enabled,
            },
            ButtonTip {
                anchor,
                side: orientation.side,
                slide,
            },
        )
    });

    // "Détails" sous "+" (colonne GAUCHE du carré) ou à la suite de "−" (rangée) — même
    // icône que l'ancien bouton "lien externe" de `combat::bottom_toolbar`. Il ouvrait le site ;
    // il ouvre la fenêtre d'historique depuis le 2026-11-28.
    let details_response = control_button(
        ui,
        details_top_left,
        DsIcon::ExternalLink,
        "watchlist-details",
        // « Historique » depuis le 2026-11-28 (demande utilisateur), quand le bouton a cessé
        // d'ouvrir le site pour ouvrir la fenêtre d'historique.
        &format!("Historique ({})", shortcuts.label(ShortcutAction::Details)),
        ControlButtonState::Enabled,
        ButtonTip {
            anchor,
            side: orientation.side,
            slide,
        },
    );
    // Le clic est seulement REMONTÉ, jamais exécuté ici. Ce bouton appelait
    // `open::that(base_url())` directement, et c'était un vrai défaut : un panneau qui produit un
    // effet hors de l'écran devient impossible à peindre sans le produire. Les captures de
    // non-régression cliquent réellement dessus (`panels.rs::
    // panneau_suivi_clic_maintenu_repasse_en_mode_repos`, `Harness::drop_at`), donc chaque
    // `cargo test` ouvrait le navigateur de la personne qui lançait la suite — signalé par
    // l'utilisateur le 2026-09-09, après plusieurs ouvertures dans la journée.
    //
    // Un panneau peint et rend compte ; ouvrir une page appartient à l'hôte, comme le bouton
    // "Options" juste en dessous le faisait déjà.
    let details = details_response.clicked();

    // "Options" sous "−" (colonne DROITE du carré) ou en bout de rangée — même icône/action que
    // l'ancien bouton de `combat::bottom_toolbar`.
    let options_response = control_button(
        ui,
        options_top_left,
        DsIcon::Option,
        "watchlist-options",
        &format!("Options ({})", shortcuts.label(ShortcutAction::Options)),
        ControlButtonState::Enabled,
        ButtonTip {
            anchor,
            side: orientation.side,
            slide,
        },
    );
    ControlRowClicks {
        rect: row_rect,
        add,
        remove: remove_response.is_some_and(|r| r.clicked()),
        options: options_response.clicked(),
        details,
    }
}

/// Ce que la rangée de contrôles a produit CETTE frame. Trois booléens plutôt qu'un, depuis que
/// "Détails" et "+" remontent eux aussi leur clic au lieu d'agir directement (navigateur pour
/// l'un, rien du tout pour l'autre jusqu'au 2026-09-13).
/// Où s'ouvre l'infobulle d'un bouton du carré : accrochée au carré entier (`anchor`) ou à son
/// bouton, et de quel côté.
#[derive(Debug, Clone, Copy)]
struct ButtonTip {
    anchor: Option<egui::Rect>,
    side: design::TooltipSide,
    /// Centrée puis glissée le long du bord, jamais réalignée (`design::Tooltip::slide`) : en
    /// rangée, pour que toutes s'ouvrent au même endroit.
    slide: bool,
}

/// L'orientation du bandeau telle que le carré de contrôle la lit : dressé ou couché, et le côté
/// où ses infobulles s'ouvrent — en dessous à l'horizontale, vers le centre du jeu à la
/// verticale (voir [`WatchlistChrome::side`]).
#[derive(Debug, Clone, Copy)]
struct ControlOrientation {
    vertical: bool,
    side: design::TooltipSide,
}

#[derive(Debug, Clone, Copy)]
struct ControlRowClicks {
    /// Le bloc des boutons tel que peint — là où les infobulles de la pastille s'accrochent.
    rect: egui::Rect,
    /// Le bouton "+" vient d'être cliqué — l'hôte ouvre la modale Options sur l'onglet « Suivi ».
    add: bool,
    /// Le bouton "−" vient d'être cliqué — le panneau bascule sa sélection multiple. Le seul des
    /// quatre dont l'effet reste DANS le bandeau.
    remove: bool,
    /// Le bouton "Options" vient d'être cliqué — l'hôte ouvre la modale Options sur l'onglet
    /// « Paramètres ».
    options: bool,
    /// Le bouton "Détails" vient d'être cliqué — l'hôte ouvre la fenêtre d'historique.
    details: bool,
}

/// État d'un bouton du carré de contrôle — trois cas, là où un `bool` n'en disait que deux.
///
/// `Active` est arrivé avec la sélection multiple (2026-09-13) : le « − » doit rester enfoncé tant
/// que le mode est ouvert, ce qu'aucune combinaison d'`enabled` ne sait dire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ControlButtonState {
    Enabled,
    /// Rien à commander : la liste est vide.
    Disabled,
    /// Le mode que ce bouton ouvre est en cours.
    Active,
}

/// Bouton du carré de contrôle — un [`design::icon_button`] posé dans un rect que ce panneau
/// calcule, plus le placement de son infobulle.
///
/// **Migration 2026-09-10 (décision utilisateur).** Ces quatre boutons passaient par
/// `panels::icon_button::paint_icon_button`, qui prenait quatre `egui::TextureHandle` en
/// paramètres : chaque appelant devait connaître et câbler ses textures. Ils nomment maintenant une
/// intention (`DsIcon::Plus`), et le manifeste résout les fichiers. Ce qui change à l'écran,
/// captures à l'appui (`overlay-testkit/tests/icon_button_migration.rs`) :
///
/// - les glyphes sont ceux du design system, calés sur l'étalon mesuré dans le jeu
///   (`tokens::ICON_BUTTON_CONTENT`) — le « − » redevient le trait fin du jeu au lieu d'une barre
///   pleine, les trois autres grossissent d'un dixième ;
/// - l'état désactivé peint `button-icon-disabled.png`, le socle grisé du jeu, au lieu d'assombrir
///   le socle de repos faute d'asset dédié à l'époque ;
/// - les socles de repos et de survol ne bougent pas d'un pixel : les fichiers d'`assets/ui/`
///   étaient déjà, octet pour octet, ceux du design system.
///
/// **Ce que le composant ne prend pas en charge, et pourquoi ça reste ici.** Le placement de
/// l'infobulle est une décision de mise en page : les quatre l'ouvrent EN DESSOUS, et en carré
/// sous le carré ENTIER (`anchor`, voir [`control_button_row`]) pour ne pas recouvrir la ligne du
/// bas. `design::icon_button` expose bien un `.tooltip()`, mais il place toujours au-dessus
/// (depuis le 2026-09-13 ; sous l'élément avant cela) et ne sait pas s'ancrer ailleurs que sur son
/// propre rectangle — l'utiliser casserait cette règle, que
/// `panneau_suivi_toutes_les_infobulles_sous_la_bande` et
/// `panneau_suivi_vide_boutons_en_ligne_infobulles_dessous` vérifient. Le composant peint et rend
/// une `Response` ; le panneau décide où poser l'infobulle.
///
/// Le paramètre `sense` disparaît en revanche : le composant sait qu'un bouton actif se clique et
/// qu'un bouton désactivé ne réagit qu'au survol. **Aucun des quatre n'est plus inerte** depuis le
/// 2026-09-13 — « + » ouvre la fenêtre Options sur l'onglet « Suivi », « − » la sélection multiple
/// de la bande. Cela ne change rien à l'apparence : depuis le correctif du 2026-09-08, la règle
/// « un appui retire le survol » est écrite `response.hovered() && !pointer.any_down()`, identique
/// pour les deux `Sense`.
///
/// Curseur "main" au survol (retour utilisateur explicite 2026-09-06) : porté par le composant,
/// comme le curseur par défaut d'un bouton désactivé.
/// Renvoie la `Response` : le clic (pour "Détails"/"Options") est géré par l'appelant
/// (`control_button_row`), qui seul connaît l'action associée à chaque bouton.
fn control_button(
    ui: &mut egui::Ui,
    top_left: egui::Pos2,
    glyph: design::DsIcon,
    log_name: &str,
    tooltip: &str,
    state: ControlButtonState,
    tip: ButtonTip,
) -> egui::Response {
    let ButtonTip {
        anchor,
        side,
        slide,
    } = tip;
    let rect = egui::Rect::from_min_size(top_left, egui::Vec2::splat(CONTROL_BUTTON_SIZE));
    let mut bouton = design::icon_button(glyph)
        .context(IconContext::FirstPlan)
        .size(CONTROL_BUTTON_SIZE)
        .enabled(state != ControlButtonState::Disabled)
        .log_name(log_name);
    if state == ControlButtonState::Active {
        // Le mode ouvert se lit sur le bouton lui-même : l'état de survol, en permanence. Même
        // procédé que l'onglet « Suivi » (`suivi_tab::list_header`) — ce design system n'a pas
        // d'état « enfoncé » distinct, l'or du survol EST sa couleur d'état.
        bouton = bouton.preview_state(design::IconButtonState::Hovered);
    }
    let response = ui.put(rect, bouton);
    // TOUJOURS en dessous (voir [`control_button_row`]), et en dessous de ce que `anchor` désigne :
    // le carré entier quand il y en a un, sans quoi l'infobulle d'un bouton du HAUT se poserait
    // par-dessus celui du bas.
    let mut infobulle = design::tooltip(&response).side(side);
    if let Some(anchor) = anchor {
        infobulle = infobulle.anchor(anchor);
    }
    if slide {
        infobulle = infobulle.slide();
    }
    infobulle.text(tooltip);
    response
}

/// Tuile d'une entrée suivie : icône réelle si le catalogue la résout et qu'elle a fini de
/// télécharger (voir doc de module), repli générique sinon.
///
/// Deux styles de cadre selon `entry.kind` :
/// - OBJET : la texture `Border-<RARETÉ>.webp` (`DsTexture::ItemBorder*`) sert de FOND de la tuile,
///   peinte AVANT l'icône (voir doc de module, correctif same-day) — sa fenêtre intérieure n'est
///   pas un trou transparent mais un aplat teinté par la rareté, l'icône (opaque) peinte par-dessus
///   en recouvre l'essentiel, ne laissant dépasser que l'anneau de rareté et un mince liseré.
/// - ENNEMI : inchangé (fond plat + bordure grise unie, peinte après l'icône — un simple contour ne
///   craint pas cet ordre) — pas de rareté, pas d'asset dédié pour l'instant (demande utilisateur :
///   « pour les monstres, on verra ultérieurement »).
///
/// Compteur incrusté dans le coin bas-droit (voir `paint_count_inline`), nom complet en tooltip —
/// jamais tronqué silencieusement sans recours, y compris avec une icône réelle (contrairement au
/// web, dont l'image elle-même porte souvent assez d'info visuelle).
/// Ce qu'une tuile du bandeau rend à [`show`] : sa réponse (pour le rang coché et l'union des
/// rectangles) et ce que le glisser-déposer y a produit.
struct Tile {
    response: egui::Response,
    reorder: crate::panels::tile_reorder::Gesture,
    /// Le crayon de la tuile vient d'être cliqué — voir [`edit_button`].
    edit_requested: bool,
}

/// Ce qu'une tuile sait d'elle-même en plus de son entrée — les deux vont ensemble (ils décident du
/// même geste) et tiennent `entry_tile` sous la limite de clippy, comme [`WatchlistAssets`] le fait
/// pour `show` : un `#[allow(clippy::too_many_arguments)]` n'aurait fait que taire le compte.
struct TileState {
    /// Côté des infobulles de la tuile et de son crayon — en dessous à
    /// l'horizontale, vers le centre du jeu à la verticale (2026-09-28).
    side: design::TooltipSide,
    /// Rang dans la bande — ce que le glisser-déposer déplace.
    index: usize,
    /// `None` hors du mode sélection, `Some(cochée)` dedans.
    selection: Option<bool>,
    /// Depuis combien de secondes cette entrée célèbre son aboutissement — `None` si elle ne
    /// célèbre pas (voir [`WatchlistCompletions::elapsed`]).
    completion: Option<f32>,
}

fn entry_tile(
    ui: &mut egui::Ui,
    icons: &UiIcons,
    catalog: &CatalogIndex,
    remote_icons: &RemoteIconStore,
    remote_icon_textures: &mut RemoteIconTextures,
    entry: &WatchlistEntry,
    etat: TileState,
) -> Tile {
    let TileState {
        side,
        index,
        selection,
        completion,
    } = etat;
    // Tout ce qui suit était peint à la main ici jusqu'au 2026-09-11 — fond, bordure de rareté,
    // icône, compteur, et surtout leur ORDRE. Il vit maintenant dans `design::item_slot`, qui
    // verrouille cet ordre par un test : la bordure sous l'icône pour un objet, le trait par-dessus
    // pour un ennemi. Ce panneau ne garde que ce qui lui appartient — résoudre l'icône distante,
    // lire la rareté au catalogue, et traduire le métier vers le design system.
    let icon_ref = match entry.kind {
        WatchlistKind::Item => catalog.find_item_icon(&entry.name, entry.catalog_id),
        WatchlistKind::Enemy => catalog.find_monster_icon(&entry.name, entry.catalog_id),
    };
    let remote_texture = icon_ref
        .as_ref()
        .and_then(|icon_ref| remote_icon_textures.resolve(ui.ctx(), remote_icons, icon_ref));
    let icon_id = match &remote_texture {
        Some(texture) => egui::load::SizedTexture::from_handle(texture),
        None => egui::load::SizedTexture::from_handle(icons.unknown_entity_texture()),
    };

    let frame = match entry.kind {
        WatchlistKind::Item => design::SlotFrame::Rarity(to_slot_rarity(
            catalog.find_item_rarity(&entry.name, entry.catalog_id),
        )),
        WatchlistKind::Enemy => design::SlotFrame::Plain,
    };

    let mut slot = design::item_slot()
        .frame(frame)
        .icon(icon_id)
        .size(TILE_SIZE)
        // **Le ton destructif** : la sélection ne sert qu'à supprimer. Même ton dans l'onglet
        // « Suivi » (`suivi_tab::tracked_tile`) — les deux écrans cochent les mêmes entrées pour
        // la même action, ils ne peuvent pas se le dire avec deux couleurs.
        .selection_tone(design::SelectionTone::Danger)
        // **La célébration d'un aboutissement** (2026-09-17) — la couronne, l'éclat et la
        // dissolution appartiennent au composant, qui les pose sur son propre anneau. Le panneau
        // ne lui donne que le temps écoulé ; la gerbe de confettis, qui déborde largement du
        // carré, reste à sa charge (voir `completion_burst`).
        .completion(completion)
        .log_name("suivi.tuile");
    if let Some(count) = slot_count(entry) {
        slot = slot.count(count);
    }
    slot = slot.glyph(slot_glyph(entry.mode));
    if let Some(cochee) = selection {
        slot = slot.selection(Some(cochee));
    }

    // **La zone cliquable appartient au panneau, pas au composant.** `design::item_slot` alloue en
    // `Sense::hover()` : un emplacement d'inventaire n'est pas un bouton, et c'est l'écran qui
    // décide s'il a un geste. Même procédé que l'onglet « Suivi » (`suivi_tab::tracked_tile`).
    // Hors sélection, la tuile se DÉPLACE (voir plus bas) ; dedans, elle se coche — jamais les
    // deux, un même appui ne peut pas vouloir dire deux choses.
    let (rect, response) = ui.allocate_exact_size(
        egui::Vec2::splat(TILE_SIZE),
        match selection {
            Some(_) => egui::Sense::click(),
            None => egui::Sense::click_and_drag(),
        },
    );
    ui.put(rect, slot);
    let response = match selection {
        Some(_) => response.on_hover_cursor(egui::CursorIcon::PointingHand),
        None => response,
    };

    // **Réordonnancement au glisser-déposer** — même mécanique que l'onglet « Suivi »
    // (`panels::tile_reorder`, partagé) : la bande in-game affiche l'ordre de la liste, elle doit
    // pouvoir le changer là où on la regarde plutôt qu'en passant par la fenêtre Options.
    let reorder = match selection {
        Some(_) => Default::default(),
        None => crate::panels::tile_reorder::handle(
            ui,
            &response,
            crate::panels::tile_reorder::Tile {
                index,
                icon: icon_id,
                frame,
                size: TILE_SIZE,
            },
        ),
    };

    // `design::tooltip` plutôt qu'un `on_hover_text` brut — voir sa doc (refonte 2026-09-06,
    // design system tooltip). EN DESSOUS de la tuile depuis le 2026-09-13 au soir, et à l'écart
    // mesuré du composant (`tokens::TOOLTIP_GAP`, 5 px) : une version intermédiaire l'ancrait plus
    // bas, au pied de la zone défilante, pour ne pas masquer une barre alors peinte sous les
    // tuiles — retour utilisateur immédiat, « tu les as mises extrêmement loin, pas dans les
    // conventions du composant ». La barre étant passée AU-DESSUS (voir `strip_scroll_area`), il
    // n'y a plus rien à éviter dessous. Tue pendant un déplacement : un nom affiché sous le
    // pointeur masquerait le liseré de la tuile visée, qu'on essaie justement de lire.
    // **Le crayon, au centre, révélé au survol** (2026-10-05 ; la flèche de réinitialisation du
    // 2026-09-18 avant lui) — voir [`edit_button`] pour ce qu'il est et quand il ne se montre pas.
    let edit = (selection.is_none() && completion.is_none() && !reorder.in_flight())
        .then(|| edit_button(ui, &response, rect, index, side))
        .flatten();
    let edit_requested = edit.as_ref().is_some_and(|bouton| bouton.clicked());
    // **Le nom ne s'ouvre que si le bouton n'est pas visé** : deux infobulles à la fois se
    // recouvriraient, et c'est « Modifier le compteur » qu'on lit alors. Tue pendant un déplacement : un
    // nom affiché sous le pointeur masquerait le liseré de la tuile visée, qu'on essaie justement
    // de lire.
    if !reorder.in_flight()
        && !edit
            .as_ref()
            .is_some_and(|bouton| bouton.contains_pointer())
    {
        design::tooltip(&response)
            .side(side)
            .text(tile_tooltip(entry));
    }
    Tile {
        response,
        reorder,
        edit_requested,
    }
}

/// **Le crayon d'une tuile** — le glyphe `Edit` sur son disque, au centre de l'emplacement,
/// révélé au survol : le même bouton, au même endroit, que le crayon de modification d'une carte
/// de héros (`panels::tile_button`). `None` quand la tuile n'est pas survolée.
///
/// Il ouvre, chez l'hôte, la **modale d'édition du compteur** (`panels::counter_edit`, demande du
/// 2026-10-05) : corriger une valeur faussée par un bug, reporter un suivi tenu avant l'overlay,
/// ou réinitialiser — la flèche `Undo` qui occupait cette place depuis le 2026-09-18, avec sa
/// confirmation, est devenue un bouton de la modale. La tuile, elle, ne dit rien de plus : le
/// disque recouvre le centre de l'icône et laisse ses coins, où vivent le glyphe de mode et le
/// compteur qu'on va modifier.
///
/// **Sans voile sur la tuile**, contrairement à la carte de héros : le voile y sert à détacher le
/// crayon d'un buste clair ; ici l'icône est petite et le disque, presque opaque, se détache seul
/// — et un voile grisait le compteur et le liseré de rareté, c'est-à-dire ce qu'on regarde.
///
/// Trois moments où il ne se montre pas, décidés par l'appelant :
/// - en **mode sélection**, où la tuile est une case à cocher et n'a qu'un geste ;
/// - pendant une **célébration**, où le compteur vient d'aboutir et la tuile s'en va ;
/// - pendant un **déplacement**, où la tuile sous le pointeur est une destination.
///
/// Le disque prend le clic, la tuile garde le glissement (hit-test d'egui : le bouton, pur clic,
/// est au-dessus ; la tuile, qui sent le glissement, reste dessous) — presser sur le disque et
/// tirer déplace donc bien la tuile, comme sur la carte de héros. Le curseur, lui, est la main du
/// bouton et non la croix de la tuile : posé après, il gagne.
fn edit_button(
    ui: &mut egui::Ui,
    tuile: &egui::Response,
    rect: egui::Rect,
    index: usize,
    side: design::TooltipSide,
) -> Option<egui::Response> {
    if !tuile.contains_pointer() {
        return None;
    }
    let bouton = crate::panels::tile_button::disc_button(
        ui,
        rect.center(),
        DsIcon::Edit,
        egui::Id::new(("suivi.modifier", index)),
    );
    // En dessous, comme le nom de la tuile — c'est la règle du bandeau (voir `entry_tile`).
    design::tooltip(&bouton)
        .anchor(rect)
        .side(side)
        .text("Modifier le compteur");
    Some(bouton)
}

/// Texte de l'infobulle d'une tuile : le nom, puis **le mode après un point médian** pour un
/// suivi à cible — « Bottes Lantha · Objectif ». Forme choisie par l'utilisateur le 2026-09-17,
/// avec le glyphe (voir [`slot_glyph`]) : la fraction seule ne dit pas dans quel sens elle se lit.
/// L'incrémental garde le nom nu, il n'y a rien à lever.
pub(crate) fn tile_tooltip(entry: &WatchlistEntry) -> String {
    match entry.mode {
        WatchlistMode::Down => format!("{} · Décompte", entry.name),
        WatchlistMode::Goal => format!("{} · Objectif", entry.name),
        WatchlistMode::Up => entry.name.clone(),
    }
}

/// Le glyphe de mode d'une tuile — voir `design::SlotGlyph` : cible en décompte, drapeau en
/// objectif, rien en incrémental. Partagé avec l'onglet « Suivi » de la fenêtre Options, qui
/// marque les mêmes entrées de la même façon.
pub(crate) fn slot_glyph(mode: WatchlistMode) -> Option<design::SlotGlyph> {
    match mode {
        WatchlistMode::Down => Some(design::SlotGlyph::Countdown),
        WatchlistMode::Goal => Some(design::SlotGlyph::Goal),
        WatchlistMode::Up => None,
    }
}

/// Traduit une entrée de suivi en compteur du design system.
///
/// Les trois modes du panneau se lisent directement : `Up` compte vers le haut sans cible, `Down`
/// et `Goal` comptent vers une cible et affichent la fraction — « restant/cible » pour l'un,
/// « fait/cible » pour l'autre, le même `count` lu dans un sens opposé, et c'est la seule
/// différence à l'écran. Ce qui est *présentation* — l'ancrage de la
/// fraction, la couleur du nombre courant, le cerne — a migré dans `design::item_slot` le
/// 2026-09-11 ; ce qui reste ici est la lecture du mode, qui est du métier.
/// **La gerbe de confettis d'un suivi qui vient d'aboutir** — 34 pièces qui partent du centre de
/// la tuile et retombent (2026-09-17).
///
/// **Ici et pas dans `design::item_slot`** : un emplacement ne peint pas hors de lui-même, et
/// cette gerbe porte jusqu'à une tuile et demie autour de son centre. Le composant, lui, garde ce
/// qui tient dans son carré — la couronne, l'éclat, la dissolution.
///
/// **Peinte sur une couche de premier plan**, pas dans le flux : les tuiles vivent dans une
/// `ScrollArea` dont le clip tranche tout ce qui dépasse, et une gerbe tranchée au ras de la bande
/// ne ressemble à rien. La couche prend le clip de la FENÊTRE, qui est déjà agrandie le temps
/// qu'un toast s'affiche (`main.rs::watchlist_target_height`) — et un toast s'affiche toujours en
/// même temps qu'une célébration, les deux naissent de la même alerte.
///
/// **La dispersion est déterministe**, tirée d'un hachage de l'index de la pièce comme les
/// particules du composant : une même seconde de célébration rend deux fois la même image, ce
/// qu'un test de capture exige. C'est la différence avec `build_confetti`, qui sème son générateur
/// sur l'horloge — le toast, lui, n'est jamais capturé à un instant précis de sa chute.
fn completion_burst(ui: &egui::Ui, centre: egui::Pos2, elapsed: f32) {
    let depart = design::tokens::ITEM_SLOT_COMPLETION_SEAL_END - BURST_LEAD;
    if elapsed < depart {
        return;
    }
    let t = elapsed - depart;
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        ui.id().with("suivi-gerbe"),
    ));
    for i in 0..BURST_PIECES {
        let (angle_brut, vitesse_brute, retard) = burst_seed(i);
        let vie = BURST_LIFE_MIN + (BURST_LIFE_MAX - BURST_LIFE_MIN) * vitesse_brute;
        let age = t - retard * BURST_STAGGER;
        if age <= 0.0 || age >= vie {
            continue;
        }
        // Vers le haut, en éventail : une gerbe qui part aussi vers le bas se confondrait avec la
        // dissolution de la tuile, qui monte au contraire.
        let angle =
            -std::f32::consts::FRAC_PI_2 + (angle_brut - 0.5) * BURST_SPREAD * std::f32::consts::PI;
        let vitesse = BURST_SPEED_MIN + (BURST_SPEED_MAX - BURST_SPEED_MIN) * vitesse_brute;
        let position = egui::pos2(
            centre.x + angle.cos() * vitesse * age,
            centre.y + angle.sin() * vitesse * age + 0.5 * BURST_GRAVITY * age * age,
        );
        let fondu = 1.0 - age / vie;
        let couleur = CONFETTI_COLORS[i % CONFETTI_COLORS.len()].gamma_multiply(fondu);
        // Le battement d'un rectangle qui tourne sur lui-même : la hauteur se pince au lieu d'une
        // vraie rotation, qui coûterait une `Shape::Path` par pièce.
        let battement = (age * BURST_SPIN + angle_brut * std::f32::consts::TAU)
            .cos()
            .abs();
        painter.rect_filled(
            egui::Rect::from_center_size(
                position,
                egui::vec2(
                    BURST_PIECE_SIZE.x,
                    BURST_PIECE_SIZE.y * (0.35 + 0.65 * battement),
                ),
            ),
            0.0,
            couleur,
        );
    }
}

/// Angle, vitesse et retard d'une pièce de la gerbe, tirés de son seul index — voir
/// [`completion_burst`] sur le pourquoi du déterminisme.
fn burst_seed(i: usize) -> (f32, f32, f32) {
    let hash = |graine: u64| {
        let mut x = graine.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        x ^= x >> 29;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x ^= x >> 32;
        (x >> 40) as f32 / (1u32 << 24) as f32
    };
    let i = i as u64 + 1;
    (hash(i * 5), hash(i * 5 + 1), hash(i * 5 + 2))
}

/// Ce dont la gerbe DEVANCE la fin de la condensation — elle part avec l'éclat, pas après lui :
/// c'est le même instant qui scelle la rareté et fait éclater la tuile.
const BURST_LEAD: f32 = 0.20;
/// Nombre de pièces — un peu plus que le toast (`CONFETTI_PIECE_COUNT`), qui les étale sur toute
/// sa largeur là où celles-ci partent d'un point.
const BURST_PIECES: usize = 34;
/// Ouverture de l'éventail, en demi-tours : 0,9 π de part et d'autre de la verticale.
const BURST_SPREAD: f32 = 0.9;
/// Vitesses de départ, en px/s.
const BURST_SPEED_MIN: f32 = 170.0;
/// Voir [`BURST_SPEED_MIN`].
const BURST_SPEED_MAX: f32 = 310.0;
/// Chute, en px/s² — assez forte pour que la gerbe retombe dans la seconde plutôt que de sortir de
/// la fenêtre par le haut.
const BURST_GRAVITY: f32 = 620.0;
/// Durées de vie d'une pièce, en secondes.
const BURST_LIFE_MIN: f32 = 0.85;
/// Voir [`BURST_LIFE_MIN`].
const BURST_LIFE_MAX: f32 = 1.35;
/// Étalement des départs, en secondes — une gerbe dont tout part à la même image se lit comme un
/// seul objet qui explose, pas comme des confettis.
const BURST_STAGGER: f32 = 0.14;
/// Vitesse du battement d'une pièce, en radians par seconde.
const BURST_SPIN: f32 = 9.0;
/// Taille d'une pièce — celle du toast (`CONFETTI_PIECE_SIZE` y vaut 8 px de côté), en un peu plus
/// étroit : une gerbe est plus dense qu'une chute, des pièces carrées s'y empâtent.
const BURST_PIECE_SIZE: egui::Vec2 = egui::vec2(5.0, 9.0);

fn slot_count(entry: &WatchlistEntry) -> Option<design::SlotCount> {
    Some(match entry.mode {
        WatchlistMode::Down | WatchlistMode::Goal => design::SlotCount::Fraction {
            current: entry.count,
            target: entry.countdown_target,
        },
        WatchlistMode::Up => design::SlotCount::Simple(entry.count),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entree(mode: WatchlistMode) -> WatchlistEntry {
        WatchlistEntry {
            name: "Bottes Lantha".to_string(),
            kind: WatchlistKind::Item,
            catalog_id: None,
            mode,
            count: 2,
            countdown_target: 5,
        }
    }

    #[test]
    fn l_infobulle_dit_le_mode_apres_le_nom_pour_un_suivi_a_cible() {
        assert_eq!(
            tile_tooltip(&entree(WatchlistMode::Goal)),
            "Bottes Lantha · Objectif"
        );
        assert_eq!(
            tile_tooltip(&entree(WatchlistMode::Down)),
            "Bottes Lantha · Décompte"
        );
        assert_eq!(tile_tooltip(&entree(WatchlistMode::Up)), "Bottes Lantha");
    }

    #[test]
    fn le_glyphe_suit_le_mode_et_manque_a_l_incremental() {
        assert_eq!(
            slot_glyph(WatchlistMode::Down),
            Some(design::SlotGlyph::Countdown)
        );
        assert_eq!(
            slot_glyph(WatchlistMode::Goal),
            Some(design::SlotGlyph::Goal)
        );
        assert_eq!(slot_glyph(WatchlistMode::Up), None);
    }

    /// Instant de référence des tests ci-dessous — `Instant` n'a pas de constructeur public à
    /// partir d'une date, on part donc de maintenant et on avance.
    fn t0() -> std::time::Instant {
        std::time::Instant::now()
    }

    fn apres(origine: std::time::Instant, secondes: f32) -> std::time::Instant {
        origine + std::time::Duration::from_secs_f32(secondes)
    }

    #[test]
    fn une_completion_celebre_puis_rend_sa_cle_a_retirer() {
        let t0 = t0();
        let mut completions = WatchlistCompletions::default();
        let duree = design::tokens::ITEM_SLOT_COMPLETION_DURATION;
        completions.push("Larme::42".to_string(), t0, duree, true);

        assert_eq!(completions.elapsed("Larme::42", t0), Some(0.0));
        assert!(completions.is_animating(apres(t0, duree / 2.0)));
        assert!(
            completions.drain_due(apres(t0, duree / 2.0)).is_empty(),
            "rien ne part avant la fin de la célébration",
        );

        let dues = completions.drain_due(apres(t0, duree + 0.01));
        assert_eq!(dues, vec!["Larme::42".to_string()], "la clé part au terme");
        assert!(
            completions.drain_due(apres(t0, duree + 1.0)).is_empty(),
            "et elle ne part qu'une fois — un second envoi réécrirait la clé du compte pour rien",
        );
    }

    #[test]
    fn sans_animation_le_retrait_est_immediat_et_aucune_tuile_ne_bouge() {
        // Case « Activer l'animation de complétion » décochée : `removal_delay_seconds` rend 0.
        // L'entrée doit partir au tick suivant, et la tuile ne doit rien jouer entre-temps.
        let t0 = t0();
        let mut completions = WatchlistCompletions::default();
        completions.push("Bois::".to_string(), t0, 0.0, true);

        assert_eq!(
            completions.elapsed("Bois::", t0),
            None,
            "aucune célébration à peindre",
        );
        assert!(!completions.is_animating(t0));
        assert_eq!(completions.drain_due(t0), vec!["Bois::".to_string()]);
    }

    #[test]
    fn sans_retrait_la_tuile_celebre_et_reste() {
        // Une célébration sans retrait : la célébration se joue, mais aucune clé ne part — et la
        // liste ne grossit pas indéfiniment, la célébration finie est oubliée. Depuis le
        // 2026-09-18, les réglages ne produisent plus ce cas (`CompletionSettings::animates`
        // exige le retrait) ; la primitive, elle, reste indépendante des cases et le garantit.
        let t0 = t0();
        let mut completions = WatchlistCompletions::default();
        let duree = design::tokens::ITEM_SLOT_COMPLETION_DURATION;
        completions.push("Croc::7".to_string(), t0, duree, false);

        assert!(completions.elapsed("Croc::7", apres(t0, 1.0)).is_some());
        assert!(completions.drain_due(apres(t0, 1.0)).is_empty());

        assert!(completions.drain_due(apres(t0, duree + 0.01)).is_empty());
        assert!(
            completions.en_cours.is_empty(),
            "une célébration sans retrait doit être oubliée une fois jouée, sinon la liste \
             grossit à chaque objet suivi jusqu'à la fin de la session",
        );
    }

    #[test]
    fn une_meme_entree_ne_celebre_pas_deux_fois_en_parallele() {
        // Cas réel possible : l'entrée est remise à sa cible depuis le site pendant qu'elle
        // célèbre, et franchit son seuil une seconde fois. La seconde remplace la première —
        // deux animations superposées sur une tuile ne veulent rien dire.
        let t0 = t0();
        let mut completions = WatchlistCompletions::default();
        let duree = design::tokens::ITEM_SLOT_COMPLETION_DURATION;
        completions.push("Larme::42".to_string(), t0, duree, true);
        completions.push("Larme::42".to_string(), apres(t0, 1.0), duree, true);

        assert_eq!(completions.en_cours.len(), 1);
        assert_eq!(
            completions.elapsed("Larme::42", apres(t0, 1.0)),
            Some(0.0),
            "l'animation repart de la seconde complétion",
        );
    }

    fn toast_de_chat(message: &str) -> WatchlistToast {
        WatchlistToast {
            name: "hello".to_string(),
            kind: WatchlistKind::Item,
            reason: WatchlistToastReason::Chat {
                channel: overlay_engine::ChatChannel::Guilde,
                word: "hello".to_string(),
                author: "Astrum Magister".to_string(),
                message: message.to_string(),
            },
            catalog_id: None,
            created_at: std::time::Instant::now(),
            confetti: Vec::new(),
            hide_at: None,
        }
    }

    /// Un contexte dont les polices existent — celles du design system, comme dans l'overlay.
    fn contexte_avec_polices() -> egui::Context {
        let ctx = egui::Context::default();
        crate::style::apply(&ctx);
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
        ctx
    }

    /// Capture utilisateur du 2026-09-28 : la carte de chat, plus large que la couche de
    /// confettis, était rognée des deux côtés par la fenêtre Suivi.
    #[test]
    fn la_place_du_toast_de_chat_contient_toute_la_carte() {
        let ctx = contexte_avec_polices();
        let court = toast_extent(&ctx, &toast_de_chat("hello"));
        assert!(court.x >= CHAT_CARD_WIDTH, "{court:?}");
        assert!(court.y >= TOAST_AREA_HEIGHT);

        // Un long message retourne plusieurs fois à la ligne : la place s'allonge avec lui.
        let long = toast_extent(&ctx, &toast_de_chat(&"bonjour à tous ".repeat(40)));
        assert_eq!(long.x, court.x);
        assert!(long.y > TOAST_AREA_HEIGHT, "{long:?}");
    }

    /// Avant la première frame, les polices n'existent pas : l'estimation garde au moins la
    /// largeur de la carte de chat, qui ne dépend pas du texte.
    #[test]
    fn la_place_du_toast_s_estime_avant_la_premiere_frame() {
        let ctx = egui::Context::default();
        let place = toast_extent(&ctx, &toast_de_chat("hello"));
        assert_eq!(place, egui::vec2(CHAT_CARD_WIDTH, TOAST_AREA_HEIGHT));
    }
}
