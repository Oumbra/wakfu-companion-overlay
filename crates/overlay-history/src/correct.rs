//! **Corrections manuelles** d'un objet : quand le référentiel porte plusieurs objets du même nom
//! (raretés différentes, « Larme d'Ogrest »…), la résolution par nom seul ne sait pas lequel le
//! log désignait, et l'utilisateur corrige à la main depuis la fenêtre d'historique — comme le
//! clic droit du site (`ItemPickerService`, `PurchaseReassignService`).
//!
//! Une ligne corrigée porte `corrected = 1` : relire le même `wakfu.log` ne l'écrase plus (voir
//! `write`). Une ligne d'objets vidée par une correction reste en base à quantité nulle plutôt que
//! d'être supprimée — sinon la relecture du log la recréerait — et les lectures l'ignorent.
//!
//! Même principe pour les combattants : la **classe** d'un personnage se choisit à la main
//! (`setManualClass` du site, par nom, pour tous ses combats : table `class_overrides`, appliquée
//! à la lecture) et un **sort** passe d'un combattant à un autre (`reassignSpell` : le log ne dit
//! jamais quelle instance a lancé une attaque quand plusieurs combattants partagent un nom).

use overlay_engine::Gender;
use rusqlite::types::ToSql;
use rusqlite::{params, params_from_iter, OptionalExtension, Transaction};
use serde_json::{Map, Value};

use crate::{HistoryError, HistoryStore};

/// Les lignes créées par une correction partielle prennent leur numéro à partir d'ici : jamais
/// celui d'une ligne que le log pourrait réécrire.
const SPLIT_LINE_BASE: i64 = 1_000_000;

/// Sens d'un objet d'échange (`trade_items.direction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradeSide {
    Acquired,
    Given,
}

impl TradeSide {
    fn as_sql(self) -> &'static str {
        match self {
            TradeSide::Acquired => "acquired",
            TradeSide::Given => "given",
        }
    }
}

impl HistoryStore {
    /// Passe `quantity` exemplaires de l'objet (`item_id`, `item_name`) du butin du combat
    /// `fight_id` sur l'objet `new_id` — tout le lot ou une partie (« 2 des 5 étaient l'autre
    /// variante »). Ils rejoignent la ligne de `new_id` si le combat en a déjà une. Rend le nombre
    /// d'exemplaires effectivement déplacés.
    pub fn reassign_fight_loot(
        &self,
        fight_id: i64,
        item_id: Option<i64>,
        item_name: Option<&str>,
        quantity: i64,
        new_id: i64,
    ) -> Result<i64, HistoryError> {
        let tx = self.conn.unchecked_transaction()?;
        let moved = reassign_lines(
            &tx,
            "fight_loot",
            &[("fight_id", &fight_id)],
            (item_id, item_name),
            quantity,
            new_id,
        )?;
        tx.commit()?;
        Ok(moved)
    }

    /// Même correction pour un objet d'un échange, dans son sens (acquis ou cédé) — le site passe
    /// par le même menu (`TradesComponent`).
    pub fn reassign_trade_item(
        &self,
        trade_id: i64,
        direction: TradeSide,
        item_id: Option<i64>,
        item_name: Option<&str>,
        quantity: i64,
        new_id: i64,
    ) -> Result<i64, HistoryError> {
        let tx = self.conn.unchecked_transaction()?;
        let moved = reassign_lines(
            &tx,
            "trade_items",
            &[("trade_id", &trade_id), ("direction", &direction.as_sql())],
            (item_id, item_name),
            quantity,
            new_id,
        )?;
        tx.commit()?;
        Ok(moved)
    }

    /// Donne au personnage `name` la classe `class_name` (clé de `CLASS_PORTRAIT_ORDER`) et le
    /// sexe `gender`, pour tous ses combats passés et à venir.
    pub fn set_class_override(
        &self,
        name: &str,
        class_name: &str,
        gender: Gender,
    ) -> Result<(), HistoryError> {
        self.conn.execute(
            "INSERT INTO class_overrides (name, class_name, gender) VALUES (?1, ?2, ?3)
             ON CONFLICT (name) DO UPDATE SET
                class_name = excluded.class_name, gender = excluded.gender",
            params![
                name,
                class_name,
                match gender {
                    Gender::F => "f",
                    Gender::M => "m",
                }
            ],
        )?;
        Ok(())
    }

    /// Passe le sort `spell` (ses dégâts, par élément et par tour) du combattant `from` au
    /// combattant `to` du combat `fight_id` — `(nom, rang de l'instance)`. Il rejoint le sort du
    /// même nom si `to` en a déjà un (`reassignHistoricalSpell` du site), et les dégâts des deux
    /// combattants suivent. Rend `false` si l'un des deux ou le sort est introuvable.
    pub fn reassign_spell(
        &self,
        fight_id: i64,
        spell: &str,
        from: (&str, i64),
        to: (&str, i64),
    ) -> Result<bool, HistoryError> {
        if from == to {
            return Ok(false);
        }
        let tx = self.conn.unchecked_transaction()?;
        let read = |who: (&str, i64)| -> Result<Option<Vec<Value>>, HistoryError> {
            let json: Option<String> = tx
                .query_row(
                    "SELECT spells FROM fight_participants
                     WHERE fight_id = ?1 AND name = ?2 AND instance_index = ?3",
                    params![fight_id, who.0, who.1],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(json.map(|json| match serde_json::from_str(&json) {
                Ok(Value::Array(spells)) => spells,
                _ => Vec::new(),
            }))
        };
        let (Some(mut source), Some(mut target)) = (read(from)?, read(to)?) else {
            return Ok(false);
        };
        let Some(position) = source
            .iter()
            .position(|line| line.get("spell").and_then(Value::as_str) == Some(spell))
        else {
            return Ok(false);
        };
        let moved = source.remove(position);
        let amount = number(moved.get("total"));
        match target
            .iter_mut()
            .find(|line| line.get("spell").and_then(Value::as_str) == Some(spell))
        {
            Some(existing) => merge_spell(existing, &moved),
            None => target.push(moved),
        }
        for (who, spells, delta) in [(from, &source, -amount), (to, &target, amount)] {
            tx.execute(
                "UPDATE fight_participants
                 SET spells = ?4, damage = damage + ?5, corrected = 1
                 WHERE fight_id = ?1 AND name = ?2 AND instance_index = ?3",
                params![
                    fight_id,
                    who.0,
                    who.1,
                    Value::Array(spells.clone()).to_string(),
                    delta
                ],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Passe les achats `ids` sur l'objet `new_id`, chacun en bloc avec sa quantité et son coût
    /// (la modale du site coche les lignes d'achat à réattribuer). Rend le nombre d'achats
    /// modifiés.
    pub fn reassign_purchases(&self, ids: &[i64], new_id: i64) -> Result<usize, HistoryError> {
        let tx = self.conn.unchecked_transaction()?;
        let mut changed = 0;
        {
            let mut update = tx.prepare(
                "UPDATE purchases SET item_id = ?2, corrected = 1
                 WHERE id = ?1 AND item_id IS NOT ?2",
            )?;
            for id in ids {
                changed += update.execute(params![id, new_id])?;
            }
        }
        tx.commit()?;
        Ok(changed)
    }
}

/// Le cœur commun : dans `table`, parmi les lignes de `owner` (colonnes = valeurs) qui portent
/// `item`, retire `quantity` exemplaires dans l'ordre des lignes et les ajoute à la ligne de
/// `new_id` (créée au besoin). Rend le nombre d'exemplaires déplacés.
fn reassign_lines(
    tx: &Transaction<'_>,
    table: &str,
    owner: &[(&str, &dyn ToSql)],
    item: (Option<i64>, Option<&str>),
    quantity: i64,
    new_id: i64,
) -> Result<i64, HistoryError> {
    let (item_id, item_name) = item;
    if item_id == Some(new_id) || quantity <= 0 {
        return Ok(0);
    }
    // `col1 = ?1 AND col2 = ?2 …`, puis les paramètres propres à chaque requête à la suite.
    let scope = owner
        .iter()
        .enumerate()
        .map(|(index, (column, _))| format!("{column} = ?{}", index + 1))
        .collect::<Vec<_>>()
        .join(" AND ");
    let next = owner.len() + 1;

    let lines: Vec<(i64, i64)> = tx
        .prepare(&format!(
            "SELECT line_index, quantity FROM {table}
             WHERE {scope} AND item_id IS ?{next} AND item_name IS ?{} AND quantity > 0
             ORDER BY line_index",
            next + 1
        ))?
        .query_map(
            params_from_iter(bind(owner, &[&item_id, &item_name])),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?
        .collect::<Result<_, _>>()?;
    let mut left = quantity;
    for (line_index, line_quantity) in lines {
        if left == 0 {
            break;
        }
        let taken = line_quantity.min(left);
        tx.execute(
            &format!(
                "UPDATE {table} SET quantity = quantity - ?{}, corrected = 1
                 WHERE {scope} AND line_index = ?{next}",
                next + 1
            ),
            params_from_iter(bind(owner, &[&line_index, &taken])),
        )?;
        left -= taken;
    }
    let moved = quantity - left;
    if moved == 0 {
        return Ok(0);
    }
    let target: Option<i64> = tx
        .query_row(
            &format!(
                "SELECT line_index FROM {table}
                 WHERE {scope} AND item_id = ?{next} AND item_name IS ?{}
                 ORDER BY line_index LIMIT 1",
                next + 1
            ),
            params_from_iter(bind(owner, &[&new_id, &item_name])),
            |row| row.get(0),
        )
        .optional()?;
    match target {
        Some(line_index) => {
            tx.execute(
                &format!(
                    "UPDATE {table} SET quantity = quantity + ?{}, corrected = 1
                     WHERE {scope} AND line_index = ?{next}",
                    next + 1
                ),
                params_from_iter(bind(owner, &[&line_index, &moved])),
            )?;
        }
        None => {
            let line_index: i64 = tx.query_row(
                &format!(
                    "SELECT MAX(?{next}, COALESCE(MAX(line_index), 0) + 1) FROM {table}
                     WHERE {scope}"
                ),
                params_from_iter(bind(owner, &[&SPLIT_LINE_BASE])),
                |row| row.get(0),
            )?;
            let columns = owner
                .iter()
                .map(|(column, _)| *column)
                .collect::<Vec<_>>()
                .join(", ");
            let placeholders = (1..=owner.len() + 4)
                .map(|index| format!("?{index}"))
                .collect::<Vec<_>>()
                .join(", ");
            tx.execute(
                &format!(
                    "INSERT INTO {table}
                        ({columns}, line_index, item_id, item_name, quantity, corrected)
                     VALUES ({placeholders}, 1)"
                ),
                params_from_iter(bind(owner, &[&line_index, &new_id, &item_name, &moved])),
            )?;
        }
    }
    Ok(moved)
}

/// Un nombre du JSON des sorts (entier, ou flottant arrondi), 0 sinon.
fn number(value: Option<&Value>) -> i64 {
    value
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|v| v.round() as i64)))
        .unwrap_or(0)
}

/// Ajoute `byElement` de `from` à celui de `into`.
fn add_elements(into: &mut Map<String, Value>, from: Option<&Value>) {
    let Some(from) = from.and_then(Value::as_object) else {
        return;
    };
    let elements = into
        .entry("byElement")
        .or_insert_with(|| Value::Object(Map::new()));
    if !elements.is_object() {
        *elements = Value::Object(Map::new());
    }
    let elements = elements
        .as_object_mut()
        .expect("objet posé juste au-dessus");
    for (element, amount) in from {
        let sum = number(elements.get(element)) + number(Some(amount));
        elements.insert(element.clone(), Value::from(sum));
    }
}

/// Fusionne le sort `moved` dans `existing` (même nom) : total, éléments, et tour par tour.
fn merge_spell(existing: &mut Value, moved: &Value) {
    let Some(into) = existing.as_object_mut() else {
        return;
    };
    let total = number(into.get("total")) + number(moved.get("total"));
    into.insert("total".to_string(), Value::from(total));
    add_elements(into, moved.get("byElement"));
    let moved_turns = moved
        .get("byTurn")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if moved_turns.is_empty() {
        return;
    }
    let turns = into
        .entry("byTurn")
        .or_insert_with(|| Value::Array(Vec::new()));
    if !turns.is_array() {
        *turns = Value::Array(Vec::new());
    }
    let turns = turns.as_array_mut().expect("tableau posé juste au-dessus");
    for moved_turn in moved_turns {
        let turn = number(moved_turn.get("turn"));
        match turns
            .iter_mut()
            .find(|existing| number(existing.get("turn")) == turn)
            .and_then(Value::as_object_mut)
        {
            Some(existing) => {
                let total = number(existing.get("total")) + number(moved_turn.get("total"));
                existing.insert("total".to_string(), Value::from(total));
                add_elements(existing, moved_turn.get("byElement"));
            }
            None => turns.push(moved_turn),
        }
    }
    turns.sort_by_key(|turn| number(turn.get("turn")));
}

/// Les valeurs de `owner`, puis `extra` : les paramètres d'une requête de [`reassign_lines`].
fn bind<'a>(owner: &[(&str, &'a dyn ToSql)], extra: &[&'a dyn ToSql]) -> Vec<&'a dyn ToSql> {
    owner
        .iter()
        .map(|(_, value)| *value)
        .chain(extra.iter().copied())
        .collect()
}
