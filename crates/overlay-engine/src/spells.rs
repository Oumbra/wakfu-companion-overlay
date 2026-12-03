//! Référentiels des sorts — `assets/spells.json` (sorts de classe) et `assets/monster-spells.json`
//! (sorts de monstres) à la racine du dépôt, embarqués dans le binaire (`include_str!`, comme les
//! polices et les assets du design system côté `overlay-ui`), indexés une seule fois chacun
//! (`SpellIndex::embedded`, `MonsterSpellIndex::embedded`) pour résoudre l'ICÔNE d'un sort lancé
//! (`session::SpellCastRecord`) dans le bloc « ligne de sorts » du panneau Combat
//! (`overlay-ui::panels::combat_spell_block`). L'UI n'interroge aucun des deux directement : elle
//! appelle [`resolve_cast`], qui choisit le référentiel d'après le camp du lanceur.
//!
//! **Les deux fichiers sont maintenus à la main par l'utilisateur.**
//!
//! - `spells.json` : 19 classes (Bellaphone ajouté le 26 nov. 2026) plus une pseudo-classe
//!   `common` de `breedId` −2 pour les sorts communs à tout le monde (Maîtrise d'Armes, Charme
//!   de Masse, Os à Moelle) ; une entrée par sort avec ses noms localisés et le chemin de son
//!   image sur le CDN `wakassets`, relatif à sa racine (`spells/2282.png` — voir
//!   [`picture_icon`]). Depuis la mise à jour du 12 sept. 2026 il couvre aussi les mécaniques
//!   de classe (Proie, Karcham/Chamrak, Bond du félin…), fusionnées dans `spells` avec les sorts
//!   de panneau.
//! - `monster-spells.json` (ajouté le 13 sept. 2026) : un tableau `{ breedId, spells }` par
//!   monstre, où `breedId` est **l'identifiant que la ligne de jointure du log donne à chaque
//!   monstre** (`[_FL_] … Grokoko breed : 4728 […] isControlledByAI=true` ↔ `breedId: 4728`) —
//!   c'est ce qui rend la résolution possible sans catalogue. Le même nom de sort existe chez
//!   plusieurs monstres (598 noms partagés sur 2 381 entrées au fichier du 13 sept.), et 69 d'entre
//!   eux avec des images différentes selon le monstre (« Coup d'Koko » : `spells/3.png` chez le
//!   Grokoko, `spells/4.png` chez le Kokoko) — d'où la clé par `breed`, jamais par le nom seul
//!   quand le `breed` est connu. Le champ `passive` du fichier est ignoré.
//!
//! **Les deux index sont construits au démarrage de l'overlay** ([`preload_embedded`], appelé par
//! `overlay-ui` avant la première frame), jamais à la demande : deux fichiers de quelques centaines
//! de Ko, très loin du budget mémoire (300 Mo, §11 du plan), et aucun à-coup au premier sort
//! affiché en combat. `embedded()` reste paresseux par construction (`OnceLock`) pour les tests et
//! tout appelant qui n'aurait pas fait le préchargement.
//!
//! Un sort absent du référentiel n'est toujours PAS une erreur ici : `find` renvoie `None` et l'UI
//! affiche un pavé « ? » (voir `combat_spell_block`) ; une entrée sans `picture` (`null`, ex.
//! Engrènement côté Sadida) est connue mais sans icône (`SpellEntry::icon` à `None`). Ce module ne
//! doit donc jamais paniquer sur un nom inconnu ou une image absente, seulement sur un fichier
//! structurellement invalide (bug de build, comme un asset corrompu — voir `embedded`).
//!
//! **Clé de résolution : nom normalisé + propriétaire du sort** ([`SpellTable::find`]). Le nom
//! seul est ambigu — « Rafale » et « Poursuite » existent chez deux classes chacun, avec des icônes
//! différentes, « Coup d'Koko » chez quatre monstres. Le propriétaire est la classe du lanceur
//! (`FighterDamage::class_name`, roster sinon `breed` du combat) côté allié, le `breed` brut de la
//! jointure (`FighterDamage::breed`) côté ennemi. Sans propriétaire connu (roster périmé, combat
//! restauré d'une version antérieure au champ `breed`, sort commun à toutes les classes —
//! pseudo-classe `common`), ou si le propriétaire ne possède pas ce sort, repli sur la PREMIÈRE
//! entrée portant ce nom, dans l'ordre du fichier — mieux qu'un « ? » pour un sort dont l'icône est
//! de toute façon la même partout, et une icône *d'un autre monstre homonyme* dans les 69 cas
//! ambigus, seulement quand le `breed` manque. Le repli ne traverse JAMAIS les deux fichiers : un
//! monstre ne reçoit pas l'icône d'un sort de classe qui porterait le même nom, ni l'inverse.
//!
//! **Troisième référentiel, commun aux deux camps : `assets/effects.json`** ([`EffectIndex`],
//! 2026-12-03). Le log nomme aussi entre parenthèses des dégâts qui ne sont pas des sorts : états
//! (« Enflammé », « Fracture »), effets nommés d'un état ou d'un sort (« Technique Suprême du
//! Lardoss », porté par l'état « Vigilance cochonne ») et passifs de classe (« Hémophilie »).
//! Ils donnaient un « ? » ou une tuile sombre. [`resolve_spell`] s'y replie quand le référentiel
//! du camp ne connaît pas le nom, ou le connaît sans image ; pour un allié, le passif de SA classe
//! passe avant le repli sur le nom seul de `spells.json`. Ce fichier est généré (skill
//! `wakfu-effects-sync`), jamais édité à la main ; les icônes d'états absentes de wakassets sont
//! servies par `cdn/states/` de l'overlay.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::catalog::{IconKind, IconRef};
use crate::class_breed::class_for_breed;
use crate::roster::normalize_wakfu_name;
use crate::session::FighterDamage;

/// Copies embarquées des référentiels — chemins relatifs à CE fichier source (même convention que
/// `overlay-ui/src/design/assets.rs` pour `assets/design-system/`).
const SPELLS_JSON: &str = include_str!("../../../assets/spells.json");
const MONSTER_SPELLS_JSON: &str = include_str!("../../../assets/monster-spells.json");

/// Une entrée d'un référentiel, réduite à ce que l'affichage consomme. `K` est le type du
/// propriétaire : la clé de classe (`&'static str`) pour `spells.json`, le `breed` du monstre
/// (`i64`) pour `monster-spells.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellEntry<K> {
    /// Identifiant Ankama du sort (`id` du fichier) — informatif, non utilisé pour l'icône.
    pub id: i64,
    /// Nom français tel qu'écrit dans le fichier (c'est aussi ce que le log affiche) — le texte de
    /// l'infobulle, préféré au nom brut du log qui est identique aux accents près.
    pub name: String,
    /// Propriétaire du sort — classe (clé interne, `"ouginak"`, voir `class_breed::class_for_
    /// breed`, ou [`COMMON_CLASS`] pour un sort commun à toutes les classes — dérivée de `breedId`,
    /// JAMAIS de `breedName` : le fichier y écrit « sacrieur », « roublard », « steamer », là où le
    /// reste du dépôt dit `sacrier`/`rogue`/`foggernaut`) ou `breed` du monstre.
    pub owner: K,
    /// Icône distante (`wakassets/spells/{n}.png`, ou `timePointBonus/{n}.png` pour un bonus PA/PM
    /// de monstre) — même circuit de téléchargement/cache que les icônes de monstres
    /// (`overlay-ui::remote_icons`), voir `IconKind::Spell` et `IconKind::TimePointBonus`. `None`
    /// pour une entrée dont le fichier n'a pas d'image (`picture: null`) : sort connu, tuile sans
    /// icône.
    pub icon: Option<IconRef>,
}

/// `breedId` de la pseudo-classe des sorts communs à toutes les classes dans `spells.json`.
const COMMON_BREED_ID: i64 = -2;
/// Nom de classe interne de cette pseudo-classe — jamais une classe d'un combattant, donc jamais
/// trouvée par la clé nom + classe : ses sorts se résolvent par le repli sur le nom seul.
pub const COMMON_CLASS: &str = "common";

/// Une classe ou un monstre du fichier — les deux référentiels ont la même forme, `spells.json`
/// porte en plus un `breedName` ignoré (voir `SpellEntry::owner`).
#[derive(Deserialize)]
struct RawOwner {
    #[serde(rename = "breedId")]
    breed_id: i64,
    spells: Vec<RawSpell>,
}

#[derive(Deserialize)]
struct RawSpell {
    id: i64,
    fr: String,
    #[serde(default)]
    picture: Option<String>,
}

/// Index en lookup O(1) d'un référentiel — voir la doc de module pour la clé de résolution. Une
/// seule structure pour les deux fichiers ([`SpellIndex`], [`MonsterSpellIndex`]) : seuls le type
/// du propriétaire et la validation du `breedId` au chargement diffèrent.
#[derive(Debug)]
pub struct SpellTable<K> {
    entries: Vec<SpellEntry<K>>,
    by_name_and_owner: HashMap<(String, K), usize>,
    /// Première entrée portant ce nom, tous propriétaires confondus (repli, voir `find`).
    by_name: HashMap<String, usize>,
}

/// Référentiel des sorts de classe (`assets/spells.json`), propriétaire = clé de classe.
pub type SpellIndex = SpellTable<&'static str>;
/// Référentiel des sorts de monstres (`assets/monster-spells.json`), propriétaire = `breed`.
pub type MonsterSpellIndex = SpellTable<i64>;

impl<K> Default for SpellTable<K> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            by_name_and_owner: HashMap::new(),
            by_name: HashMap::new(),
        }
    }
}

impl<K: Hash + Eq + Copy> SpellTable<K> {
    /// Construit l'index depuis un fichier déjà désérialisé : `owner_of` traduit le `breedId` de
    /// chaque groupe en propriétaire, ou `None` pour l'ignorer avec un avertissement plutôt que de
    /// faire échouer tout le chargement.
    fn from_raw(owners: Vec<RawOwner>, owner_of: impl Fn(i64) -> Option<K>) -> Self {
        let mut table = SpellTable::default();
        for owner in owners {
            let Some(key) = owner_of(owner.breed_id) else {
                tracing::warn!(
                    breed_id = owner.breed_id,
                    "propriétaire inconnu dans un référentiel de sorts, entrées ignorées"
                );
                continue;
            };
            for spell in owner.spells {
                let icon = spell.picture.as_deref().and_then(|picture| {
                    let icon = picture_icon(picture);
                    if icon.is_none() {
                        tracing::warn!(
                            spell = %spell.fr,
                            picture,
                            "image d'un référentiel de sorts hors des dossiers connus, \
                             entrée gardée sans icône"
                        );
                    }
                    icon
                });
                table.insert(SpellEntry {
                    id: spell.id,
                    name: spell.fr,
                    owner: key,
                    icon,
                });
            }
        }
        table
    }

    fn insert(&mut self, entry: SpellEntry<K>) {
        let idx = self.entries.len();
        let key = normalize_wakfu_name(&entry.name);
        self.by_name_and_owner
            .entry((key.clone(), entry.owner))
            .or_insert(idx);
        self.by_name.entry(key).or_insert(idx);
        self.entries.push(entry);
    }

    /// Résout un sort par son nom (brut du log ou du fichier, normalisation `normalize_wakfu_name`
    /// des deux côtés) et son propriétaire — voir la doc de module pour l'ordre des replis. `None`
    /// si aucune entrée ne porte ce nom, quel que soit le propriétaire.
    pub fn find(&self, spell_name: &str, owner: Option<K>) -> Option<&SpellEntry<K>> {
        self.entries.get(self.entry_index(spell_name, owner)?)
    }

    /// Position dans `entries` de l'entrée que `find` renverrait — séparée de `find` pour
    /// `resolve_cast` : une clé de classe empruntée (`&'a str`, celle de `FighterDamage`) force
    /// par covariance la table `SpellTable<&'static str>` à se lire comme `SpellTable<&'a str>`
    /// le temps de l'appel ; un index (sans durée de vie) laisse ensuite lire l'entrée dans la
    /// table statique, et rendre un `ResolvedSpell<'static>`.
    /// Comme `entry_index`, sans le repli sur le nom seul : l'entrée de ce propriétaire, ou rien.
    fn exact_index(&self, spell_name: &str, owner: K) -> Option<usize> {
        self.by_name_and_owner
            .get(&(normalize_wakfu_name(spell_name), owner))
            .copied()
    }

    fn entry_index(&self, spell_name: &str, owner: Option<K>) -> Option<usize> {
        let key = normalize_wakfu_name(spell_name);
        owner
            .and_then(|owner| self.by_name_and_owner.get(&(key.clone(), owner)))
            .or_else(|| self.by_name.get(&key))
            .copied()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl SpellIndex {
    /// Index du référentiel de classe embarqué, construit au premier appel puis partagé — le
    /// fichier est petit (quelques centaines d'entrées), le coût est négligeable et payé une fois.
    /// Panique si le JSON embarqué est structurellement invalide : bug de build, pas un cas
    /// runtime (le test `le_referentiel_embarque_est_valide` le détecte avant).
    pub fn embedded() -> &'static SpellIndex {
        static INDEX: OnceLock<SpellIndex> = OnceLock::new();
        INDEX.get_or_init(|| {
            SpellIndex::from_json_str(SPELLS_JSON)
                .expect("assets/spells.json embarqué invalide — référentiel corrompu au build")
        })
    }

    /// Construit l'index depuis le contenu JSON du référentiel (format d'`assets/spells.json` :
    /// tableau de classes `{ breedName, breedId, spells: [{ id, fr, en, es, pt, picture }] }`, les
    /// champs non listés dans `RawOwner`/`RawSpell` sont ignorés). Une classe dont le `breedId` ne
    /// correspond ni à une classe jouable (`class_for_breed`) ni à la pseudo-classe commune
    /// (`COMMON_BREED_ID`) est ignorée avec un avertissement.
    pub fn from_json_str(json: &str) -> Result<Self, serde_json::Error> {
        let classes: Vec<RawOwner> = serde_json::from_str(json)?;
        Ok(SpellTable::from_raw(classes, |breed_id| {
            if breed_id == COMMON_BREED_ID {
                Some(COMMON_CLASS)
            } else {
                class_for_breed(breed_id)
            }
        }))
    }
}

impl MonsterSpellIndex {
    /// Index du référentiel de monstres embarqué — même construction que [`SpellIndex::embedded`]
    /// (580 Ko, ~2 400 entrées au 13 sept. 2026), déclenchée au démarrage par [`preload_embedded`].
    pub fn embedded() -> &'static MonsterSpellIndex {
        static INDEX: OnceLock<MonsterSpellIndex> = OnceLock::new();
        INDEX.get_or_init(|| {
            MonsterSpellIndex::from_json_str(MONSTER_SPELLS_JSON).expect(
                "assets/monster-spells.json embarqué invalide — référentiel corrompu au build",
            )
        })
    }

    /// Construit l'index depuis le contenu JSON du référentiel (format d'`assets/monster-spells.
    /// json` : tableau de monstres `{ breedId, spells: [{ id, fr, en, es, pt, picture, passive? }]
    /// }`). Tout `breedId` est accepté tel quel : c'est un identifiant de monstre, pas une classe.
    pub fn from_json_str(json: &str) -> Result<Self, serde_json::Error> {
        let monsters: Vec<RawOwner> = serde_json::from_str(json)?;
        Ok(SpellTable::from_raw(monsters, Some))
    }
}

/// Construit les trois index embarqués (classes, monstres, effets) maintenant plutôt qu'au premier
/// sort affiché — à appeler au démarrage de l'overlay (voir la doc de module). Idempotent, sans
/// effet si déjà fait. Renvoie le nombre d'entrées (classes, monstres, effets) pour le journal.
pub fn preload_embedded() -> (usize, usize, usize) {
    (
        SpellIndex::embedded().len(),
        MonsterSpellIndex::embedded().len(),
        EffectIndex::embedded().len(),
    )
}

/// Ce que l'UI consomme pour une tuile du bloc « ligne de sorts » — voir [`resolve_cast`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedSpell<'a> {
    /// Nom du référentiel (accents du fichier), texte de l'infobulle.
    pub name: &'a str,
    /// `None` : entrée connue mais sans image dans le fichier (tuile sombre, sans « ? »).
    pub icon: Option<&'a IconRef>,
}

/// Résout un sort lancé par `fighter` dans le référentiel de son camp : `spells.json` par la
/// classe du lanceur pour un allié, `monster-spells.json` par son `breed` pour un ennemi — voir la
/// doc de module pour les replis. `None` : sort absent du référentiel de ce camp (pavé « ? »).
/// C'est le SEUL point d'entrée de l'UI : `combat_spell_block` ne sait pas quel fichier répond.
pub fn resolve_cast(fighter: &FighterDamage, spell: &str) -> Option<ResolvedSpell<'static>> {
    resolve_spell(
        fighter.is_ally,
        fighter.class_name.as_deref(),
        fighter.breed,
        spell,
    )
}

/// Même résolution que [`resolve_cast`], à partir de ce qu'un combat **enregistré** garde de son
/// lanceur (fenêtre d'historique) : son camp, sa classe (clé interne, `"iop"`) pour un allié, son
/// `breed` (l'id du monstre) pour un ennemi.
pub fn resolve_spell(
    is_ally: bool,
    class_name: Option<&str>,
    breed: Option<i64>,
    spell: &str,
) -> Option<ResolvedSpell<'static>> {
    let effects = EffectIndex::embedded();
    let from_effect = |e: &'static EffectEntry| ResolvedSpell {
        name: e.name.as_str(),
        icon: Some(&e.icon),
    };
    // Entrée du référentiel du camp : gagne si elle a une image ; sinon gardée pour la fin (tuile
    // sombre) au cas où `effects.json` ne connaîtrait pas non plus le nom.
    let camp: Option<ResolvedSpell<'static>> = if is_ally {
        let index = SpellIndex::embedded();
        // Le sort de la classe du lanceur d'abord, puis son passif homonyme, et seulement ensuite
        // le repli sur le nom seul (sort d'une autre classe) : « Hémophilie » d'un Sram est son
        // passif, pas l'état du même nom.
        if let Some(idx) = class_name.and_then(|class| index.exact_index(spell, class)) {
            let entry = &index.entries[idx];
            if entry.icon.is_some() {
                return Some(ResolvedSpell {
                    name: entry.name.as_str(),
                    icon: entry.icon.as_ref(),
                });
            }
        }
        if let Some(passive) = class_name.and_then(|class| effects.find_passive(spell, class)) {
            return Some(from_effect(passive));
        }
        index.entry_index(spell, class_name).map(|idx| {
            let entry = &index.entries[idx];
            ResolvedSpell {
                name: entry.name.as_str(),
                icon: entry.icon.as_ref(),
            }
        })
    } else {
        MonsterSpellIndex::embedded()
            .find(spell, breed)
            .map(|entry| ResolvedSpell {
                name: entry.name.as_str(),
                icon: entry.icon.as_ref(),
            })
    };
    match camp {
        Some(resolved) if resolved.icon.is_some() => Some(resolved),
        _ => effects.find(spell, None).map(from_effect).or(camp),
    }
}

/// Chemin du référentiel qui répond pour ce camp — pour le message qui dit à l'utilisateur quel
/// fichier compléter quand un sort est inconnu (`combat_spell_block::warn_unknown_spell_once`).
pub fn referential_path(is_ally: bool) -> &'static str {
    if is_ally {
        "assets/spells.json"
    } else {
        "assets/monster-spells.json"
    }
}

/// L'icône d'une entrée à partir de son chemin `picture` — `<dossier>/<numéro>.png`, relatif à
/// la racine `wakassets` (`spells/2282.png` → `IconKind::Spell` + `2282`, `timePointBonus/9.png`
/// → `IconKind::TimePointBonus` + `9`). Le dossier choisit le genre, le numéro est ce qu'`IconRef`
/// transporte : `IconRef::image_path` reconstruit le même chemin, que l'overlay demande à
/// wakassets puis à son propre CDN (`overlay_sync::client::icon_urls`) et d'après lequel
/// `overlay_sync::icon_cache` nomme son fichier de cache. Les référentiels ne portent pas l'URL
/// du CDN (`https://vertylo.github.io/wakassets/…`), seulement le chemin : un préfixe absolu, un
/// dossier inconnu ou une extension autre que `.png` donnent `None` — entrée connue sans icône,
/// signalée au journal. Le test `toutes_les_images_des_referentiels_sont_dans_un_dossier_connu`
/// garantit que les fichiers embarqués n'en contiennent aucun.
pub fn picture_icon(picture: &str) -> Option<IconRef> {
    let (folder, file) = picture.split_once('/')?;
    let kind = PICTURE_FOLDERS
        .iter()
        .find_map(|(name, kind)| (*name == folder).then_some(*kind))?;
    let gfx_id = file.strip_suffix(".png")?;
    if gfx_id.is_empty() || gfx_id.contains(['/', '\\', '.']) {
        return None;
    }
    Some(IconRef {
        kind,
        gfx_id: gfx_id.to_string(),
    })
}

/// Dossiers `wakassets` admis dans le champ `picture` des référentiels, et le genre d'icône de
/// chacun — miroir de `IconRef::primary_folder` pour ces deux genres, et de `ALLOWED_FOLDERS` du
/// relais d'icônes du site (`server/icons/proxy.ts`, dépôt `wakfu-companion`).
pub const PICTURE_FOLDERS: &[(&str, IconKind)] = &[
    ("spells", IconKind::Spell),
    ("timePointBonus", IconKind::TimePointBonus),
    ("monstersfamily", IconKind::MonsterFamily),
    ("bossIllustrations", IconKind::BossIllustration),
    // L'image d'un faux donjon : son boss (`FAUX_DONJONS` de `tools/referentiel`, 2026-11-28).
    ("monsters", IconKind::Monster),
    // États, effets nommés et passifs d'`assets/effects.json` (2026-12-03).
    ("states", IconKind::State),
];

/// Ce que `assets/effects.json` range sous un nom — voir [`EffectIndex`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EffectKind {
    /// Effet nommé `[se] (Nom)` : le nom que le log écrit entre parenthèses pour un dégât porté
    /// par un état ou un sort (« Technique Suprême du Lardoss », dégât de « Vigilance cochonne »).
    Effect,
    /// État (« Enflammé », « Fracture »), icône `states/<gfx>.png`.
    State,
    /// Passif de classe (« Hémophilie » chez le Sram), absent de `spells.json` qui ne garde que
    /// les sorts actifs.
    Passive,
}

/// Une entrée d'`assets/effects.json` — toujours avec une icône : le générateur écarte ce qui
/// n'en a pas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectEntry {
    /// Identifiant Ankama de l'effet, de l'état ou du sort passif — informatif.
    pub id: i64,
    /// Nom français, texte de l'infobulle.
    pub name: String,
    pub kind: EffectKind,
    /// Classe d'un passif (clé interne, `"sram"`), `None` pour un état ou un effet.
    pub class: Option<&'static str>,
    pub icon: IconRef,
}

#[derive(Deserialize)]
struct RawEffect {
    id: i64,
    fr: String,
    kind: EffectKind,
    #[serde(default, rename = "breedId")]
    breed_id: Option<i64>,
    picture: String,
}

/// Référentiel des états, effets nommés et passifs (`assets/effects.json`) — le repli de
/// [`resolve_spell`] quand le référentiel du camp ne connaît pas un nom du log, ou le connaît sans
/// image.
///
/// **Le fichier est généré, jamais édité à la main** : skill `wakfu-effects-sync` du dépôt des
/// skills privés, qui lit les données du client hors jeu (`contents/bdata`, textes `i18n`) et les
/// instantanés mémoire des sorts. Son **ordre est l'ordre de préférence** : pour un nom porté par
/// plusieurs entrées, la première l'emporte. Le générateur écrit d'abord les effets nommés (c'est
/// ce que le log nomme), l'icône la plus fréquente du nom en tête, puis les états, puis les passifs.
/// Seule exception : un passif de la classe du lanceur passe avant tout (« Hémophilie » d'un Sram
/// prend l'icône de son passif, comme en jeu, pas celle de l'état homonyme).
#[derive(Debug, Default)]
pub struct EffectIndex {
    entries: Vec<EffectEntry>,
    by_name: HashMap<String, usize>,
    /// Passifs de classe portant ce nom, toutes classes (une poignée au plus) — voir `find_passive`.
    passives_by_name: HashMap<String, Vec<usize>>,
}

const EFFECTS_JSON: &str = include_str!("../../../assets/effects.json");

impl EffectIndex {
    /// Index embarqué, construit une fois (voir [`preload_embedded`]). Panique si le JSON embarqué
    /// est invalide : bug de build, détecté avant par `le_referentiel_des_effets_est_valide`.
    pub fn embedded() -> &'static EffectIndex {
        static INDEX: OnceLock<EffectIndex> = OnceLock::new();
        INDEX.get_or_init(|| {
            EffectIndex::from_json_str(EFFECTS_JSON)
                .expect("assets/effects.json embarqué invalide — référentiel corrompu au build")
        })
    }

    /// Construit l'index depuis le format d'`assets/effects.json` : tableau
    /// `{ id, fr, kind: "effect"|"state"|"passive", breedId?, picture }`. Une image hors des
    /// dossiers connus, ou un passif d'une classe inconnue, est ignoré avec un avertissement.
    pub fn from_json_str(json: &str) -> Result<Self, serde_json::Error> {
        let raw: Vec<RawEffect> = serde_json::from_str(json)?;
        let mut index = EffectIndex::default();
        for e in raw {
            let Some(icon) = picture_icon(&e.picture) else {
                tracing::warn!(effect = %e.fr, picture = %e.picture, "image d'effet hors des dossiers connus, entrée ignorée");
                continue;
            };
            let class = match (e.kind, e.breed_id) {
                // Passif commun à toutes les classes : même pseudo-classe que dans `spells.json`,
                // jamais une classe de combattant, donc trouvé par le nom seul.
                (EffectKind::Passive, Some(COMMON_BREED_ID)) => Some(COMMON_CLASS),
                (EffectKind::Passive, Some(breed)) => match class_for_breed(breed) {
                    Some(class) => Some(class),
                    None => {
                        tracing::warn!(effect = %e.fr, breed, "passif d'une classe inconnue, entrée ignorée");
                        continue;
                    }
                },
                _ => None,
            };
            let idx = index.entries.len();
            let key = normalize_wakfu_name(&e.fr);
            if class.is_some() {
                index
                    .passives_by_name
                    .entry(key.clone())
                    .or_default()
                    .push(idx);
            }
            index.by_name.entry(key).or_insert(idx);
            index.entries.push(EffectEntry {
                id: e.id,
                name: e.fr,
                kind: e.kind,
                class,
                icon,
            });
        }
        Ok(index)
    }

    /// Le passif `spell_name` de la classe `class` — `None` si la classe n'en a pas de ce nom.
    pub fn find_passive(&self, spell_name: &str, class: &str) -> Option<&EffectEntry> {
        self.passives_by_name
            .get(&normalize_wakfu_name(spell_name))?
            .iter()
            .map(|&idx| &self.entries[idx])
            .find(|e| e.class == Some(class))
    }

    /// Première entrée du fichier portant ce nom (voir la doc du type pour l'ordre), avec le
    /// passif de `class` en priorité s'il existe.
    pub fn find(&self, spell_name: &str, class: Option<&str>) -> Option<&EffectEntry> {
        if let Some(entry) = class.and_then(|class| self.find_passive(spell_name, class)) {
            return Some(entry);
        }
        self.entries
            .get(*self.by_name.get(&normalize_wakfu_name(spell_name))?)
    }

    pub fn entries(&self) -> &[EffectEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::Gender;

    fn fighter(
        name: &str,
        is_ally: bool,
        class_name: Option<&str>,
        breed: Option<i64>,
    ) -> FighterDamage {
        FighterDamage {
            name: name.to_string(),
            is_ally,
            total_damage: 0,
            total_heal: 0,
            total_armor: 0,
            class_name: class_name.map(str::to_string),
            gender: Gender::M,
            xp_gained: 0,
            spells: Default::default(),
            heal_spells: Default::default(),
            armor_spells: Default::default(),
            turn_spells: Default::default(),
            is_ko: false,
            last_turn_casts: Vec::new(),
            last_turn: 0,
            breed,
        }
    }

    #[test]
    fn le_referentiel_embarque_est_valide() {
        let index = SpellIndex::embedded();
        assert!(index.len() >= 400, "{} entrées seulement", index.len());
    }

    #[test]
    fn le_referentiel_monstre_embarque_est_valide() {
        let index = MonsterSpellIndex::embedded();
        assert!(index.len() >= 2000, "{} entrées seulement", index.len());
    }

    /// Les sorts communs (pseudo-classe `common`, `breedId` −2) se résolvent pour n'importe quelle
    /// classe de lanceur, par le repli sur le nom seul.
    #[test]
    fn un_sort_commun_se_resout_pour_toute_classe() {
        let index = SpellIndex::embedded();
        for class in [Some("iop"), Some("sadida"), None] {
            let entry = index.find("Charme de Masse", class).expect("sort commun");
            assert_eq!(entry.owner, COMMON_CLASS);
            assert_eq!(entry.id, 5623);
        }
    }

    /// Les mécaniques de classe ajoutées au référentiel le 12 sept. (auparavant en pavé « ? »).
    #[test]
    fn les_mecaniques_de_classe_sont_presentes() {
        let index = SpellIndex::embedded();
        for (spell, class) in [
            ("Proie", "ouginak"),
            ("Karcham", "pandawa"),
            ("Chamrak", "pandawa"),
            ("Bond du félin", "ecaflip"),
        ] {
            let entry = index
                .find(spell, Some(class))
                .unwrap_or_else(|| panic!("{spell}"));
            assert_eq!(entry.owner, class);
            assert!(entry.icon.is_some(), "{spell} sans image");
        }
    }

    /// Une entrée sans `picture` reste connue (nom, classe) mais sans icône — jamais un échec de
    /// chargement de tout le référentiel.
    #[test]
    fn une_entree_sans_image_est_connue_sans_icone() {
        let index = SpellIndex::from_json_str(
            r#"[{"breedName":"iop","breedId":8,"spells":[{"id":2,"fr":"B","picture":null},{"id":3,"fr":"C"}]}]"#,
        )
        .unwrap();
        assert_eq!(index.len(), 2);
        assert!(index.find("B", Some("iop")).unwrap().icon.is_none());
        assert!(index.find("C", Some("iop")).unwrap().icon.is_none());
    }

    #[test]
    fn toutes_les_images_des_referentiels_sont_dans_un_dossier_connu() {
        for (file, json) in [
            ("spells.json", SPELLS_JSON),
            ("monster-spells.json", MONSTER_SPELLS_JSON),
        ] {
            let owners: Vec<RawOwner> = serde_json::from_str(json).unwrap();
            for owner in owners {
                for spell in owner.spells {
                    let Some(picture) = spell.picture else {
                        continue; // entrée sans image, connue sans icône (voir la doc de module)
                    };
                    let icon = picture_icon(&picture);
                    assert!(
                        icon.is_some(),
                        "{file} : {} ({}) : image hors des dossiers connus (`PICTURE_FOLDERS`) ou \
                         URL absolue — `IconRef::image_path` ne saurait pas la reconstruire : {}",
                        spell.fr,
                        spell.id,
                        picture
                    );
                    // Le chemin du fichier est exactement celui que l'overlay demandera à l'API.
                    assert_eq!(icon.unwrap().image_path(), picture, "{file} : {}", spell.fr);
                }
            }
        }
    }

    #[test]
    fn resout_par_nom_normalise_et_classe() {
        let index = SpellIndex::embedded();
        let entry = index
            .find("hachure", Some("ouginak"))
            .expect("Hachure (Ouginak)");
        assert_eq!(entry.name, "Hachure");
        assert_eq!(entry.owner, "ouginak");
        assert_eq!(entry.icon.as_ref().unwrap().image_path(), "spells/6262.png");
    }

    /// « Rafale » existe chez deux classes : la classe du lanceur départage, le repli sans classe
    /// prend la première du fichier plutôt que rien.
    #[test]
    fn un_nom_ambigu_est_departage_par_la_classe() {
        let index = SpellIndex::embedded();
        let classes: Vec<&str> = index
            .entries
            .iter()
            .filter(|e| normalize_wakfu_name(&e.name) == "rafale")
            .map(|e| e.owner)
            .collect();
        assert!(
            classes.len() >= 2,
            "le doublon a disparu du fichier : {classes:?}"
        );
        for class in &classes {
            assert_eq!(index.find("Rafale", Some(class)).unwrap().owner, *class);
        }
        assert_eq!(
            index.find("Rafale", None).unwrap().owner,
            classes[0],
            "sans classe : première entrée du fichier"
        );
    }

    #[test]
    fn une_classe_sans_ce_sort_retombe_sur_le_nom_seul() {
        let index = SpellIndex::embedded();
        // Hachure est Ouginak ; demandé pour un Iop (roster périmé), on préfère l'icône Ouginak
        // à rien du tout.
        assert_eq!(index.find("Hachure", Some("iop")).unwrap().owner, "ouginak");
    }

    #[test]
    fn un_sort_absent_du_referentiel_donne_none() {
        let index = SpellIndex::embedded();
        assert!(index.find("Sort qui n'existe pas", Some("iop")).is_none());
        assert!(index.find("Sort qui n'existe pas", None).is_none());
    }

    #[test]
    fn le_nom_de_classe_vient_du_breed_id_pas_du_breed_name() {
        let index = SpellIndex::embedded();
        // « sacrieur » dans le fichier, `sacrier` partout ailleurs dans le dépôt.
        assert!(index.entries.iter().any(|e| e.owner == "sacrier"));
        assert!(!index.entries.iter().any(|e| e.owner == "sacrieur"));
    }

    #[test]
    fn picture_icon_lit_le_dossier_et_le_numero() {
        let spell = picture_icon("spells/2282.png").unwrap();
        assert_eq!(spell.kind, IconKind::Spell);
        assert_eq!(spell.gfx_id, "2282");
        assert_eq!(spell.image_path(), "spells/2282.png");
        let bonus = picture_icon("timePointBonus/9.png").unwrap();
        assert_eq!(bonus.kind, IconKind::TimePointBonus);
        assert_eq!(bonus.image_path(), "timePointBonus/9.png");
        // Ni URL absolue (l'ancien format), ni dossier inconnu, ni autre extension, ni numéro
        // qui sortirait du dossier.
        for bad in [
            "https://vertylo.github.io/wakassets/spells/2282.png",
            "aptitudes/12.png",
            "spells/2282.jpg",
            "spells/2282",
            "2282.png",
            "spells/",
            "spells/../1.png",
            "spells/a/1.png",
        ] {
            assert!(picture_icon(bad).is_none(), "{bad}");
        }
    }

    /// Un chemin hors des dossiers connus n'empêche pas le chargement : l'entrée est là, sans
    /// icône, et l'index ne panique jamais sur un fichier maintenu à la main.
    #[test]
    fn un_dossier_inconnu_donne_une_entree_sans_icone() {
        let index = SpellIndex::from_json_str(
            r#"[{"breedName":"iop","breedId":8,"spells":[{"id":2,"fr":"B","picture":"autre/2.png"}]}]"#,
        )
        .unwrap();
        assert!(index.find("B", Some("iop")).unwrap().icon.is_none());
    }

    #[test]
    fn une_classe_inconnue_est_ignoree_sans_echec() {
        let index = SpellIndex::from_json_str(
            r#"[{"breedName":"x","breedId":99,"spells":[{"id":1,"fr":"A","picture":"a.png"}]},
                {"breedName":"iop","breedId":8,"spells":[{"id":2,"fr":"B","picture":"b.png"}]}]"#,
        )
        .unwrap();
        assert_eq!(index.len(), 1);
        assert_eq!(index.find("B", Some("iop")).unwrap().id, 2);
    }

    /// « Coup d'Koko » existe chez quatre monstres avec deux images : c'est le `breed` de la
    /// jointure (4728 = Grokoko, 4729 = Kokoko dans le log de parité) qui départage.
    #[test]
    fn coup_d_koko_est_departage_par_le_breed() {
        let index = MonsterSpellIndex::embedded();
        let grokoko = index.find("Coup d'Koko", Some(4728)).expect("Grokoko");
        let kokoko = index.find("coup d'koko", Some(4729)).expect("Kokoko");
        assert_eq!(grokoko.owner, 4728);
        assert_eq!(kokoko.owner, 4729);
        assert_eq!(grokoko.icon.as_ref().unwrap().gfx_id, "3");
        assert_eq!(kokoko.icon.as_ref().unwrap().gfx_id, "4");
    }

    /// Sans `breed` (combat restauré d'avant le champ) ou avec un `breed` qui ne possède pas ce
    /// sort : première entrée du fichier portant ce nom, jamais `None` tant que le nom existe.
    #[test]
    fn un_monstre_sans_breed_connu_retombe_sur_le_nom_seul() {
        let index = MonsterSpellIndex::embedded();
        let first = index.find("Coup d'Koko", None).expect("nom connu");
        assert_eq!(index.find("Coup d'Koko", Some(-1)).unwrap(), first);
        assert!(index
            .find("Sort de monstre inexistant", Some(4728))
            .is_none());
    }

    /// `resolve_cast` choisit le fichier d'après le camp : un allié ne trouve jamais un sort de
    /// monstre, un monstre jamais un sort de classe — même si le nom existe dans l'autre fichier.
    /// Le seul repli commun est `effects.json` : « Hachure » chez un ennemi, c'est l'état Hachure
    /// (`states/7514.png`), jamais l'icône du sort Ouginak.
    #[test]
    fn resolve_cast_ne_traverse_jamais_les_deux_referentiels() {
        let ally = fighter("Anonyme-Ouginak1", true, Some("ouginak"), Some(15));
        let enemy = fighter("Grokoko", false, None, Some(4728));

        let hachure = resolve_cast(&ally, "Hachure").expect("sort de classe");
        assert_eq!(hachure.name, "Hachure");
        assert_eq!(hachure.icon.unwrap().image_path(), "spells/6262.png");
        let etat = resolve_cast(&enemy, "Hachure").expect("état Hachure");
        assert_eq!(etat.icon.unwrap().image_path(), "states/7514.png");

        let koko = resolve_cast(&enemy, "Coup d'Koko").expect("sort de monstre");
        assert_eq!(koko.name, "Coup d'Koko");
        assert_eq!(koko.icon.unwrap().image_path(), "spells/3.png");
        let etat = resolve_cast(&ally, "Coup d'Koko").expect("état Coup d'Koko");
        assert_eq!(etat.icon.unwrap().kind, IconKind::State);
    }

    #[test]
    fn un_nom_inconnu_partout_donne_none() {
        assert!(resolve_spell(true, Some("iop"), None, "Rien de tel dans le jeu").is_none());
        assert!(resolve_spell(false, None, Some(2714), "Rien de tel dans le jeu").is_none());
    }

    #[test]
    fn le_referentiel_des_effets_est_valide() {
        let index = EffectIndex::embedded();
        assert!(index.len() >= 5000, "{} entrées seulement", index.len());
        let raw: Vec<RawEffect> = serde_json::from_str(EFFECTS_JSON).unwrap();
        assert_eq!(
            raw.len(),
            index.len(),
            "une entrée a été écartée au chargement"
        );
        for e in &raw {
            let icon = picture_icon(&e.picture).unwrap_or_else(|| {
                panic!(
                    "{} ({}) : image hors des dossiers connus : {}",
                    e.fr, e.id, e.picture
                )
            });
            assert_eq!(icon.image_path(), e.picture);
            assert!(
                matches!(icon.kind, IconKind::State | IconKind::Spell),
                "{} : {}",
                e.fr,
                e.picture
            );
            assert_eq!(
                e.kind == EffectKind::Passive,
                e.breed_id.is_some(),
                "{}",
                e.fr
            );
        }
        for kind in [EffectKind::Effect, EffectKind::State, EffectKind::Passive] {
            assert!(
                index.entries().iter().any(|e| e.kind == kind),
                "{kind:?} absent"
            );
        }
    }

    /// Les icônes d'états absentes de wakassets sont servies par le CDN de l'overlay : chaque
    /// `states/<gfx>.png` qui y est copié par le générateur doit être référencé, et réciproquement
    /// le dossier ne doit pas se vider par accident.
    #[test]
    fn les_icones_d_etats_du_cdn_sont_presentes() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../cdn/states");
        let files: Vec<String> = std::fs::read_dir(&dir)
            .expect("cdn/states")
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        assert!(
            files.len() >= 16,
            "{} icônes seulement dans cdn/states",
            files.len()
        );
        for file in &files {
            let path = format!("states/{file}");
            assert!(
                EFFECTS_JSON.contains(&format!("\"picture\":\"{path}\"")),
                "{path} copié sur le CDN mais jamais référencé par effects.json"
            );
            let bytes = std::fs::read(dir.join(file)).unwrap();
            assert!(
                bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "{path} n'est pas un PNG"
            );
        }
    }

    /// Les tuiles sombres signalées le 2026-12-03 sur deux combats (Oumbra le Sram, Toudoux
    /// Affaire, le Lardevil) : chaque nom du log résout l'icône que le jeu affiche.
    #[test]
    fn les_effets_du_log_ont_l_icone_du_jeu() {
        for (is_ally, class, breed, name, expected) in [
            (
                true,
                Some("sram"),
                None,
                "Rupture violente",
                "states/5980.png",
            ),
            (true, Some("sram"), None, "Hémophilie", "spells/5123.png"),
            (true, Some("iop"), None, "Contre-attaque", "states/5980.png"),
            (true, Some("iop"), None, "Enflammé", "states/688.png"),
            (true, Some("iop"), None, "Fracture", "states/5170.png"),
            (
                false,
                None,
                Some(2714),
                "Vigilance cochonne",
                "states/1813.png",
            ),
            (
                false,
                None,
                Some(2714),
                "Technique Suprême du Lardoss",
                "states/1813.png",
            ),
        ] {
            let resolved = resolve_spell(is_ally, class, breed, name)
                .unwrap_or_else(|| panic!("{name} : introuvable"));
            let icon = resolved
                .icon
                .unwrap_or_else(|| panic!("{name} : tuile sans icône"));
            assert_eq!(icon.image_path(), expected, "{name}");
        }
    }

    /// Le passif ne vaut que pour sa classe : « Hémophilie » chez un ennemi ou un allié d'une
    /// autre classe, c'est l'état (`states/1016.png`).
    #[test]
    fn un_passif_ne_vaut_que_pour_sa_classe() {
        for (is_ally, class) in [(true, Some("iop")), (false, None), (true, None)] {
            let resolved = resolve_spell(is_ally, class, None, "Hémophilie").unwrap();
            assert_eq!(resolved.icon.unwrap().image_path(), "states/1016.png");
        }
    }

    /// L'ordre du fichier départage les homonymes ; un passif de la classe demandée passe devant.
    #[test]
    fn effect_index_respecte_l_ordre_du_fichier() {
        let index = EffectIndex::from_json_str(
            r#"[{"id":1,"fr":"A","kind":"effect","picture":"states/1.png"},
                {"id":2,"fr":"a","kind":"state","picture":"states/2.png"},
                {"id":3,"fr":"A","kind":"passive","breedId":4,"picture":"spells/3.png"},
                {"id":4,"fr":"B","kind":"state","picture":"autre/4.png"},
                {"id":5,"fr":"C","kind":"passive","breedId":999,"picture":"spells/5.png"}]"#,
        )
        .unwrap();
        assert_eq!(index.len(), 3, "dossier inconnu et classe inconnue écartés");
        assert_eq!(index.find("A", None).unwrap().id, 1);
        assert_eq!(index.find("A", Some("iop")).unwrap().id, 1);
        assert_eq!(index.find("A", Some("sram")).unwrap().id, 3);
        assert!(index.find("B", None).is_none());
    }

    #[test]
    fn referential_path_nomme_le_fichier_du_camp() {
        assert_eq!(referential_path(true), "assets/spells.json");
        assert_eq!(referential_path(false), "assets/monster-spells.json");
    }
}
