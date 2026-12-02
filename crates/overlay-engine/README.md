# `overlay-engine` — L2 : frontière métier

`LineBatch` (overlay-ingest) → `LogEntry` typés (parseur natif `LogParser`, porté depuis le
TypeScript du dépôt web) → `SessionSnapshot` (agrégation Rust) — voir
[`docs/plan-architecture.md`](../../docs/plan-architecture.md) §2, §9, §12.

## Contenu

| Module | Rôle |
| --- | --- |
| `log_parser.rs` | `LogParser` natif : parseur ligne à ligne de `wakfu.log` (regex traduites du TypeScript `log-parser.ts` du dépôt web, même dédoublonnage multi-compte, même rattachement aux combats). Le garde-fou « monstre connu » est une closure `KnownMonsterFn` passée à `LogParser::new`. |
| `parser_engine.rs` | `LogParserEngine` : enveloppe `Mutex<LogParser>` + catalogue partagé (`Arc<ArcSwap<CatalogIndex>>`). Expose `new()`, `set_catalog()`, `parse_lines()`, `reset()`, `close_fight()`. Infaillible : `EngineError` est une enum vide, gardée pour la signature de `session::Engine`. |
| `model.rs` | Types `LogEntry` (enum Rust) produits par `log_parser.rs`, consommés par `session.rs`. Ce ne sont plus un miroir `serde` d'un TypeScript : aucun JSON ne circule entre JS et Rust. |
| `session.rs` | `Engine` (gère la sémantique `is_initial_load`/reset, §5.3) + `SessionState` : agrégation **en Rust**, pas vendue — dégâts par combattant du combat en cours, récap de session (kamas, XP, combats, butin), nombre de tours (`turn_count`, miroir de `registerFightTurn`). Volontairement minimal, voir le commentaire de module pour ce qui manque (`StatsStoreService`, §14 point 3). Inclut un portage complet de `InitiativeSeat`/`resolveNextActor` (`stats-store.service.ts`) pour distinguer plusieurs combattants qui partagent EXACTEMENT le même nom (pack du même monstre) — voir plus bas. |
| `dungeon_run.rs` | Port complet de `findDungeonForEnemies`/`groupDungeonRuns` (`fight-image.util.ts`/`dungeon-run-grouping.util.ts`) : résolution du donjon d'un combat (boss simple, brèche, brèche ultime) et regroupement des salles d'un run multi-combats — câblé via `session::SessionState::resolve_dungeon_assignment`, mais borné à l'historique de la session locale en cours (comme côté web) : renforcé côté serveur pour le cas cross-session/cross-client, voir `history.rs::FightPayload::dungeon_id`. |
| `class_breed.rs` | Port de `wakfu-class-breed-ids.data.ts` (breed → classe, uniquement déterministe pour un allié confirmé) + `class-portraits.data.ts::CLASS_PORTRAIT_ORDER` (ligne d'une classe dans la planche de portraits, utilisée par `overlay-ui`). |
| `roster.rs` | `RosterIndex` : lecture seule du roster de personnages déclaré par l'utilisateur (réglages locaux `local_settings.rs`, clé `roster` ; copié une fois du compte, voir `overlay-sync`), lookup O(1) par nom normalisé (`normalize_wakfu_name`, port de `wakfu-name.util.ts`). Priorité sur `breed` dans `session.rs::resolve_ally_class`, comme `EntityClassifierService.getDetectedClass` côté web. |
| `watchlist.rs` | `WatchlistState` : comptage du Suivi (§9 du plan) **porté en Rust plutôt que vendu** (§14 point 3 — logique isolée, sans rapport avec les heuristiques kamas/HDV qui motivent le choix B du §2) — définitions locales (`config.toml` de l'hôte), compteurs incrémentés et persistés localement. Détecte aussi les alertes de décompte à 0 (`WatchlistAlert`, drainées par `Engine::drain_watchlist_alerts`). |
| `catalog.rs` | `CatalogIndex` : lot L3 réduit au strict nécessaire pour résoudre l'icône réelle (`IconRef`) d'un objet/monstre suivi — lookup O(1) par id (prioritaire) ou nom normalisé, depuis l'index compact `GET /api/v1/catalog/` (tuples positionnels, voir `overlay-sync`). Pas encore le reste du lot (recettes, familles de monstres, donjons, repli hors-ligne embarqué). |

## Pourquoi un parseur natif (et non plus du TypeScript exécuté par QuickJS)

La décision initiale (§2 du plan) était de vendre le `LogParser` TypeScript du dépôt web et de
l'exécuter sous QuickJS, pour n'avoir qu'une seule implémentation de la logique métier. Elle a été
remplacée le 2026-12-02 : le parseur est désormais porté en Rust (`log_parser.rs`) et évolue
directement ici. Le dépôt web n'est plus une référence à suivre, puisqu'il est abandonné (cap « tout
en local » du 2026-11-27). Le spike S2 (`spikes/s2-engine-quickjs/`) reste l'historique de la
mesure QuickJS (~28 000 lignes/s).

Garanties de cette réécriture : un test différentiel a donné les mêmes sorties entre QuickJS et
Rust sur 5 857 entrées des logs de test et environ 11 000 lignes synthétiques, pour tous les
découpages de lots. Ce test est figé dans `tests/parseur_lots.rs` (empreinte de la sortie).

## Tests

```
cargo test -p overlay-engine
```

Sur le **vrai** `wakfu.log` copié depuis le dépôt web (`tests/wakfu.log`, 10 975 lignes, même
fichier que S2) — pas un fichier synthétique : vérifie un récap plausible (combats, XP, dégâts non
nuls), l'invariant « un rattrapage découpé en plusieurs `LineBatch` (à cause de
`MAX_BATCH_LINES`) donne le même résultat qu'un lot unique », et qu'un lot en direct après
rattrapage ne réinitialise pas l'état.

## Combattants homonymes dans un même combat (`InitiativeSeat`)

Retour utilisateur 2026-09-02 : « il n'y a que quatre monstres qui sont toujours affichés, pas
plus » sur des combats en affichant visiblement plus — cause racine : le log ne relie JAMAIS une
ligne de dégâts/soin à un `fighterId` précis (seule la ligne de jointure `[_FL_]` le porte), et
Wakfu autorise plusieurs ennemis du même pack à partager EXACTEMENT le même nom affiché. La version
initiale de `upsert_fighter` dédupliquait par nom exact, fusionnant silencieusement ces instances.

Corrigé par un portage complet de l'heuristique du web (`InitiativeSeat`, `resolveNextActor`,
`registerFightTurn` — `stats-store.service.ts`) : chaque combat suit une file de « sièges »
d'initiative, mise à jour à chaque ligne « X lance le sort Y » (`SpellCast`) — la ligne suivante de
dégâts/soin est attribuée au dernier siège résolu pour ce nom. Adapté en Rust avec une différence
assumée : à la place du web (qui perd silencieusement les dégâts d'un nom ambigu sans `SpellCast`
préalable), le repli ici retombe sur la première instance jointe de ce nom — jamais de perte
silencieuse de dégâts. Ambiguïté résiduelle documentée et non résolue (comme côté web) : deux
instances homonymes dont les tours se suivent sans aucun autre acteur entre les deux fusionnent sur
le même siège.

## Invocations exclues du récap (`summonedBy`)

Retour utilisateur 2026-09-02 (captures d'écran à l'appui) : l'invocation d'un allié (mécanisme,
totem) s'affichait à tort côté ennemis — `wakfu.log` logue TOUJOURS `isControlledByAI=true` pour
une invocation, quel que soit le camp réel de son invocateur. `session.rs` suit maintenant
`FighterJoinedEntry::summoned_by` (résolu par le parseur, `log_parser.rs`, porté de `log-parser.ts::parseFighterJoin`) :
une entrée dont `summoned_by` est renseigné n'obtient jamais de ligne dans le récap, ni ses dégâts
« bruts » (non réattribués à l'invocateur par le parser) ne créditent qui que ce soit — miroir du
`return` anticipé de `registerFighterJoin`/du filtre `summonNames` (`stats-store.service.ts`).

Protégé contre le cas inverse (un vrai monstre qui se révèle EXACTEMENT comme une invocation aux
yeux du parser — mimique, brèche — sans jamais avoir été annoncé par une ligne « X: Invoque ... »)
par le garde-fou « monstre connu » : une closure `KnownMonsterFn` passée à `LogParser::new` par
`parser_engine.rs::LogParserEngine::new`, qui consulte `overlay_engine::CatalogIndex` en temps réel
(`Engine::set_catalog`, relayé par `overlay-ui` à chaque rechargement du catalogue). C'est
l'équivalent de `StatsStoreService` côté web (`isKnownMonsterName`), adapté à `CatalogIndex`. Ce
garde-fou remplace l'ancienne fonction `hostIsKnownMonsterName` posée sur les globals QuickJS.
