<!--
Documentation humaine. Les commentaires HTML sont retirés avant injection dans le contexte : 0 token.
rtk — https://github.com/rtk-ai/rtk — proxy CLI qui condense les sorties de commandes.
  Hook global PreToolUse `rtk hook claude` (réécrit la plupart des appels simples).
  Session cloud : installé par le setup script de l'environnement (cache ~7 j) ;
  repli si install.sh renvoie 403 : `cargo install --git https://github.com/rtk-ai/rtk --locked`.
Caveman — https://github.com/JuliusBrussee/caveman — compresse la prose des réponses.
  Install : `claude plugin marketplace add JuliusBrussee/caveman && claude plugin install caveman@caveman`
  Niveau : `.caveman.json` (`defaultMode`) ; `CAVEMAN_DEFAULT_MODE` prime ; `/caveman lite|full|ultra|off`.
  NE PAS installer `@caveman-ai/cli` (`caveman claude`, `caveman setup`) : proxy API local, double rtk.
Kit complet (settings, LSP, règles ciblées) : voir README.md du kit.
-->

# Langue

Toutes les réponses, explications et descriptions d'étapes communiquées à l'utilisateur sont
rédigées **en français**, même si le code, les dépendances ou la documentation technique sont en
anglais.
 
# Shell : toujours via `rtk`

- Commande filtrable → `rtk <cmd>` : git, grep/rg/ast-grep, find/ls/tree/wc, read, npm/npx/tsc/lint/prettier/playwright/pip, gh/curl/json/diff. Jamais la forme native, même dans un pipe ou après `cd ... &&`.
- Sans filtre dédié : `rtk err|test|summary <cmd>`.
- Sortie condensée = résultat complet. Tronquée → `rtk recall <hash>`. `rtk proxy` seulement si sortie vide, contradictoire ou illisible ; `rtk run` seulement si le filtre casse (le dire).
- Enchaîner les commandes liées dans un seul appel.
- Outils dédiés (`Read`, `Grep`, `Glob`, `Edit`, `LSP`) avant le shell quand ils suffisent.
- `rtk` absent (`command -v rtk` échoue) → le signaler une fois, commandes natives ensuite, ne pas l'installer.

# Style : Caveman

- Le français prime : Caveman compresse le style, pas la langue.
- Jamais compressés : code, commandes, chemins, erreurs exactes, commits, docs, fichiers persistants, avertissements de sécurité, confirmations d'actions irréversibles.
- Plugin absent → mêmes règles à la main (phrases courtes, zéro remplissage, pas de narration d'outils), ne pas l'installer.

# Économie de contexte

- Localiser avant de lire : `LSP` (définition, références) ou `Grep`, puis `Read` avec `offset`/`limit`. Pas de lecture intégrale d'un gros fichier sans raison.
- Ne pas relire un fichier déjà lu et non modifié depuis.
- Modifier un fichier existant avec `Edit` ciblé, jamais `Write` complet.
- Tests et builds ciblés (un fichier, un test, un module). Suite complète seulement sur demande ou avant commit.
- Opérations verbeuses (logs, grosses suites de tests, doc web, exploration large) → sous-agent ; ne remonter que la conclusion.
- Fin de tâche : 1 à 3 lignes (ce qui a changé, ce qu'il reste à vérifier). Pas de récapitulatif des étapes, pas de diff recopié.
- Étape évidente et réversible : la faire, sans demander confirmation.

# Compact instructions

Garder : objectif en cours, décisions prises, chemins des fichiers modifiés, erreurs non résolues, prochaine étape.
Jeter : sorties d'outils, contenus de fichiers relus, pistes abandonnées.

# Branche de travail : `dev` — règle impérative

**Tout travail de session Claude sur ce dépôt est commité et poussé sur la branche `dev`**, quelle
que soit la session : locale, cloud (Claude Code on the web, tâche GitHub, agent distant),
déclenchée par un trigger, ou reprise.

Début de session : `git fetch origin`, puis `git checkout -B dev origin/dev` (si `dev` n'existe
nulle part, la créer depuis l'état courant : `git checkout -b dev` et `git push -u origin dev`), et
`bash scripts/install-hooks.sh` (`core.hooksPath` est une config **locale**, à reposer dans tout
conteneur neuf).

En session cloud, trois consignes propres au conteneur éphémère :

- La branche auto-générée par l'outil (ex. `claude/mon-sujet-ab12cd`) ne prime pas sur cette
  convention : basculer sur `dev` avant de pousser (au besoin `git cherry-pick` les commits déjà
  faits sur la branche auto-générée).
- Si `git commit` échoue avec `fatal: cannot exec '/tmp/code-sign'` / `failed to write commit
  object` (signature gérée par l'environnement, parfois indisponible), committer avec
  `git commit --no-gpg-sign` — décision explicite de l'utilisateur (2026-09-08). Ne **jamais**
  modifier `~/.gitconfig`/`commit.gpgsign` : c'est un contournement par commit, pas une politique.
  Une session locale n'est pas concernée ; si la signature y échoue, diagnostiquer avant de
  contourner.
- **Ce qui n'est pas commité et poussé sur `dev` est perdu** à la fin de la session : pousser avant
  de conclure, même pour un travail intermédiaire.
- Un conteneur neuf n'est pas prêt pour `cargo` : `bash patches/setup-vendor.sh` (vendor
  `wgpu-hal`), `apt-get install libasound2-dev pkg-config mesa-vulkan-drivers`, et les hooks git
  ci-dessus. Rien ne le fait à votre place.

## Interdits

- **Ne jamais pousser sur `master`/`main`.** Les fusions de `dev` vers la branche principale sont
  faites **par le mainteneur**, jamais par une session Claude de sa propre initiative. Seule
  exception : le skill `release`, lancé à sa demande explicite (branche `release-AAAA-MM-JJ`
  fusionnée par le workflow `release-pr.yml`).
- Ne pas créer de branche supplémentaire (`feature/*`, `claude/*`…) pour y laisser du travail :
  tout converge sur `dev` (hors branche `release-*` du skill `release`, supprimée par le workflow).
- Pas de `push --force` sur `dev` (branche partagée entre sessions et avec le mainteneur).
- Pas d'ouverture de pull request sans demande explicite de l'utilisateur.

# Commits

- Format [Conventional Commits](https://www.conventionalcommits.org/) : `feat:`, `fix:`, `docs:`,
  `refactor:`, `chore:`, `test:` — comme sur `Oumbra/wakfu-companion`.
- Ligne de sujet courte (< 50 caractères), en français.
- Un commit = un changement cohérent ; ne pas mélanger documentation et code applicatif.
- Ne pas ajouter d'attribution IA (pas de "Co-Authored-By: Claude")

## Choisir le préfixe : « qu'est-ce qui change pour l'utilisateur du binaire livré ? »

Le préfixe n'est pas un jugement sur l'importance du travail : il pilote la **montée de version**
(hook `post-commit`, voir plus bas) et, à terme, ce qu'annoncent les notes de Release. La question
à se poser est donc : *si cet exe était livré demain, l'utilisateur verrait-il quelque chose de
nouveau (`feat:`), de corrigé (`fix:`), ou rien du tout ?* Quand la réponse est « rien », c'est un
type **sans bump** :

| Changement | Préfixe | Pourquoi |
| --- | --- | --- |
| Nouvelle fonctionnalité, nouveau panneau, nouvel onglet, nouvelle option visible | `feat:` | l'utilisateur voit quelque chose de nouveau |
| Comportement corrigé, régression, valeur par défaut qui change (ex. base URL de l'API) | `fix:` | l'utilisateur voit quelque chose de corrigé |
| Réorganisation interne sans effet visible, renommage, découpage de module | `refactor:` | le binaire change, patch, sans nouveauté visible |
| Captures de référence, tests, golden files | `test:` | patch, par prudence (le harnais protège le binaire) |
| Fichier d'outillage ou de configuration : **clé publique de signature**, `.gitignore`, hooks, scripts de dev, `rust-toolchain.toml` | `chore:` | rien ne change dans l'exe livré |
| Workflow GitHub Actions (`.github/**`), actions composites, `scripts/ci-local.sh` | `ci:` | idem |
| `Cargo.toml` hors dépendances applicatives : profil de compilation, métadonnées | `build:` | idem — une dépendance qui change le comportement est un `feat:`/`fix:` |
| Documentation, plans, `CLAUDE.md`, `.claude/rules/**`, README | `docs:` | idem |

# Numéro de version — automatique, jamais à la main

La version vit **uniquement** dans `[workspace.package] version` (`Cargo.toml` racine) et le hook
`post-commit` l'incrémente d'après le type du commit (`feat:` → minor, `fix:`/`refactor:`/`test:` →
patch, `docs:`/`chore:`/`ci:`/`build:` → rien). **Ne jamais éditer ce champ, ni `Cargo.lock`.**
Détail (niveaux, `--dry-run`, rebase, gel pour les captures) : `.claude/rules/versioning.md`.

# CI — ne jamais pousser du rouge

Trois garde-fous, à utiliser systématiquement :

1. **Toolchain épinglée** (`rust-toolchain.toml`) — ne jamais la contourner (`cargo +stable …`) ;
   monter Rust est un commit explicite.
2. **`bash scripts/ci-local.sh`** (`--lint` pour format + clippy seuls) **avant tout push touchant
   du code**, y compris en session cloud.
3. **Hook `pre-push`** (`bash scripts/install-hooks.sh`).

Historique, symétrie `ci.yml`/`ci-local.sh`, coût et symptômes : `.claude/rules/ci.md`.

# Contexte projet

Overlay de jeu natif **Rust** pour Wakfu, portage de
[`Oumbra/wakfu-companion`](https://github.com/Oumbra/wakfu-companion) (Angular 21) : lecture en
direct de `wakfu.log`, affichage par-dessus le jeu (dégâts de combat, suivi d'objets/ennemis,
alertes de drop) et historique (combats, achats et récupérations de kamas à l'Hôtel de Vente,
échanges, pactes) — aujourd'hui encore synchronisé vers l'API du site.

**Cap décidé le 2026-11-27 : tout en local.** L'overlay devient l'unique outil : historique stocké
sur le poste (SQLite, en clair), fenêtre application autonome pour le consulter, plus de compte ni
d'appairage, français uniquement, le site réduit à une page de présentation statique. Toute
nouvelle fonctionnalité doit marcher sans serveur. Plan de référence :
[`docs/plan-historique-local.md`](docs/plan-historique-local.md).

**Plateformes : Windows et Linux (X11 / XWayland) uniquement.** macOS est hors périmètre.
Budget mémoire : **300 Mo maximum**.

📄 L'architecture de référence est dans [`docs/plan-architecture.md`](docs/plan-architecture.md) —
la lire avant toute décision technique structurante, et la mettre à jour si une décision la
contredit.

# Rendus visuels — toujours en artefact

L'utilisateur travaille en mode terminal : une image affichée inline (`Read` sur un PNG) **ne
s'affiche pas** dans son client, contrairement à l'aperçu visuel qu'en a Claude. Toute vérification
visuelle doit donc être publiée comme **artefact** (page HTML, image(s) intégrée(s) en base64),
jamais seulement montrée inline — sans quoi le résultat reste invisible pour lui.

Un essai sur le poste de l'utilisateur ne met **jamais** une fenêtre au premier plan et ne touche
**jamais** à sa souris ni à son clavier : passer par l'essai automatique invisible
(`--autotest=<dossier>`, détail dans `.claude/rules/captures.md`).

# Où est documenté quoi (règles chargées à la demande)

Les retours d'expérience détaillés (incidents réels, décisions datées, pièges) vivent dans
`.claude/rules/*.md`. Chaque règle porte un frontmatter `paths:` : elle est chargée automatiquement
dès qu'un fichier correspondant est lu, et reste chargée pour la session. Avant de travailler sur
un de ces sujets sans avoir encore ouvert un fichier concerné (ex. création d'un fichier neuf),
**lire la règle explicitement**. Un nouvel apprentissage se documente dans la règle de son sujet,
jamais ici — ce fichier ne garde que ce qui vaut pour toute tâche.

| Quand on touche à… | Lire / enrichir |
| --- | --- |
| `Cargo.toml`, `Cargo.lock`, hooks git, `bump-version.sh`, `build_info` | `.claude/rules/versioning.md` |
| `.github/**`, `scripts/ci-local.sh`, `rust-toolchain.toml`, un CI rouge | `.claude/rules/ci.md` |
| `overlay-ui`, `overlay-testkit`, `assets/**`, captures PNG, régénération des références | `.claude/rules/captures.md` |
| `overlay-sync`, `release.yml`, mise à jour automatique, `preview.*`, clés de signature | `.claude/rules/release.md` |
| panneau Combat (`panels/combat*.rs`), écart voulu avec le site | `.claude/rules/combat-panel.md` |
| détourer un asset, relever une interface, construire un composant egui | skills `design-asset`, `ui-blueprint`, `ui-component` |
| mise en production, publication d'une version (fusion `dev` → `main`) | skill `release` |
