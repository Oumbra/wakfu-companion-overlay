# `overlay-sync` — réseau : appairage, import, icônes, mise à jour

Auth native par appairage (device pairing) + récupération en lecture seule du roster de
personnages du compte — voir [`docs/plan-architecture.md`](../../docs/plan-architecture.md) §7.2,
§12, §14 point 2. Télécharge aussi les icônes du jeu (wakassets, puis le CDN de l'overlay) et
les mises à jour signées. Le catalogue, les recettes, les donjons et les serveurs de jeu sont
embarqués depuis le 2026-11-27 (`overlay_engine::referentiel`, `docs/plan-historique-local.md`).

## Contenu

| Module | Rôle |
| --- | --- |
| `pairing.rs` | `pair_and_wait(on_started)` : `POST /api/v1/auth/native/pair`, affiche le code (callback `on_started`, appelé avant tout sondage), ouvre le navigateur par défaut (`open`, best-effort), sonde `POST /api/v1/auth/native/poll` toutes les ~3 s jusqu'à confirmation/expiration. |
| `token_store.rs` | `save_token`/`load_token`/`clear_token` — trousseau OS (`keyring`) en priorité, repli fichier `0600` explicite (jamais silencieux, `tracing::warn!`) sous le dossier de données de l'app (`directories::ProjectDirs`) si aucun trousseau n'est disponible. |
| `client.rs` | Le temps de la période d'import (jusqu'en janvier 2027) : `fetch_account_id(token)` (`GET /api/v1/auth/me`, valide le jeton), `fetch_history_page` (les quatre `GET /api/v1/history/*`), `mark_history_imported` (`POST /api/v1/history/imported`), `fetch_account_settings_data(token)` (`GET /api/v1/settings`, une fois par poste, pour remplir `local-settings.json`), suppression de la session native (`DELETE /api/v1/auth/native/session`, fin de chaque connexion). La rotation du jeton a été retirée le 2026-11-29 avec la connexion persistante. Plus aucune écriture de réglages ni d'historique depuis le 2026-11-29. `icon_urls(paths)` : les URL d'une icône, wakassets (`vertylo.github.io/wakassets`) puis CDN de l'overlay (`oumbra.github.io/wakfu-companion-overlay`, dossier `cdn/` publié par `pages.yml`). `fetch_public_bytes(url)` : octets bruts d'une URL publique, sans authentification. Origine de l'API configurable (`WAKFU_COMPANION_API_URL`, repli sur la prod pour tous les profils — voir la note ci-dessous) ; les icônes ne passent jamais par cette origine. |
| `icon_cache.rs` | Cache disque des icônes (un PNG par genre et `gfx_id`, jamais d'expiration — le contenu d'un `gfx_id` donné ne change pas). |

## Pourquoi `ureq` plutôt que `reqwest`+`tokio`

Ce crate ne fait que quelques requêtes ponctuelles (appairage, import, mise à jour), toujours sur
son propre thread (`overlay-ui` le spawn dédié, jamais le thread Engine ni le main thread) —
jamais sur un chemin chaud. La file d'envoi (L5) a tourné sur `ureq` aussi, puis a été retirée le
2026-11-29 : `reqwest`+`tokio` n'a jamais été nécessaire.

## Origine de l'API : la prod pour tous les profils

`DEFAULT_BASE_URL` (`client.rs`) vaut `https://wakfu-companion.com` quel que soit le profil de
compilation (2026-11-29). Avant, un `build.rs` faisait viser le déploiement dev
(`claude-dev.wakfu-companion.com`) à tout exe hors Release ; ce déploiement a été retiré avec les
previews du site. Pour essayer contre une base locale, poser `WAKFU_COMPANION_API_URL`
(`http://localhost:8788`, `npm start` du dépôt `wakfu-companion`). Sans surcharge, une récupération
d'historique lancée depuis un exe de debug marque le vrai compte comme récupéré.

## Ce qui manque volontairement ici

- Pas de session persistante depuis le 2026-11-29 : le jeton ne vit que le temps d'une
  récupération d'historique (`overlay_ui::history_recovery`, jamais enregistré) ou de la fin d'une
  session laissée par une version antérieure (`token_store::load_token`, puis `clear_token`).
- L'overlay fonctionne sans compte : `overlay-engine::session` retombe sur `breed` sans roster
  tant que l'utilisateur n'a pas saisi ses personnages.

## Tests

La logique de classification classe/roster/breed est testée côté `overlay-engine` (roster pur,
sans réseau) — voir `crates/overlay-engine/README.md`. Ce crate n'a pour l'instant pas de test
réseau automatisé : la vérification réelle (pairing bout en bout contre l'API déployée) suit la
même contrainte que côté serveur (`wakfu-companion/CLAUDE.md`) — non joignable depuis ce sandbox,
à confirmer après déploiement.
