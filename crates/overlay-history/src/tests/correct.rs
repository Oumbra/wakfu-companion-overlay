//! Corrections manuelles d'un objet (`correct`) : butin d'un combat, achats.

use super::*;

/// Le butin du combat `f1` : `(item_id, quantité)` des lignes non vides, dans l'ordre.
fn loot(store: &HistoryStore) -> Vec<(Option<i64>, i64)> {
    store.fights().unwrap()[0]
        .loot
        .iter()
        .map(|line| (line.item_id, line.quantity))
        .collect()
}

fn fight_id(store: &HistoryStore) -> i64 {
    store.fights().unwrap()[0].id
}

#[test]
fn corriger_tout_le_lot_change_l_objet_de_la_ligne() {
    let mut store = store();
    record(&mut store, &[fight("f1", 1, &[("Bouftou", 1)])]);
    let id = fight_id(&store);
    assert_eq!(
        store
            .reassign_fight_loot(id, Some(10), None, 2, 11)
            .unwrap(),
        2
    );
    assert_eq!(loot(&store), vec![(Some(11), 2)]);
}

#[test]
fn corriger_une_partie_du_lot_ajoute_une_ligne() {
    let mut store = store();
    record(&mut store, &[fight("f1", 1, &[("Bouftou", 1)])]);
    let id = fight_id(&store);
    assert_eq!(
        store
            .reassign_fight_loot(id, Some(10), None, 1, 11)
            .unwrap(),
        1
    );
    assert_eq!(loot(&store), vec![(Some(10), 1), (Some(11), 1)]);
    // Le reste rejoint la ligne déjà corrigée au lieu d'en créer une troisième.
    assert_eq!(
        store
            .reassign_fight_loot(id, Some(10), None, 5, 11)
            .unwrap(),
        1
    );
    assert_eq!(loot(&store), vec![(Some(11), 2)]);
}

#[test]
fn relire_le_log_n_efface_pas_une_correction() {
    let mut store = store();
    let events = [fight("f1", 1, &[("Bouftou", 1)])];
    record(&mut store, &events);
    let id = fight_id(&store);
    store
        .reassign_fight_loot(id, Some(10), None, 1, 11)
        .unwrap();
    record(&mut store, &events);
    assert_eq!(
        loot(&store),
        vec![(Some(10), 1), (Some(11), 1)],
        "la ligne corrigée garde sa quantité, la ligne vidée ne revient pas"
    );
}

#[test]
fn corriger_un_achat_resiste_a_la_relecture() {
    let mut store = store();
    let purchase = SyncEvent {
        kind: HistoryEventKind::Purchase,
        signature: "p1".to_string(),
        payload: HistoryPayload::Purchase(PurchasePayload {
            item_id: Some(10),
            item_name: None,
            quantity: 5,
            total_cost: 1500,
            occurred_at: "2026-11-27T11:00:00.000Z".to_string(),
            game_server: None,
        }),
    };
    record(&mut store, std::slice::from_ref(&purchase));
    let id = store.purchases().unwrap()[0].id;
    assert_eq!(store.reassign_purchases(&[id], 11).unwrap(), 1);
    assert_eq!(store.reassign_purchases(&[id], 11).unwrap(), 0, "déjà fait");
    record(&mut store, &[purchase]);
    assert_eq!(store.purchases().unwrap()[0].item_id, Some(11));
}

#[test]
fn corriger_un_objet_d_echange_dans_son_sens() {
    let mut store = store();
    let item = |direction, quantity| TradeItemPayload {
        direction,
        item_id: Some(10),
        item_name: None,
        quantity,
    };
    let trade = SyncEvent {
        kind: HistoryEventKind::Trade,
        signature: "t1".to_string(),
        payload: HistoryPayload::Trade(TradePayload {
            peer_name: "Anonyme-42".to_string(),
            self_name: "Anonyme-Iop1".to_string(),
            occurred_at: "2026-11-27T12:00:00.000Z".to_string(),
            kamas_acquired: 0,
            kamas_given: 0,
            game_server: None,
            items: vec![
                item(TradeDirection::Acquired, 3),
                item(TradeDirection::Given, 1),
            ],
        }),
    };
    record(&mut store, std::slice::from_ref(&trade));
    let id = store.trades().unwrap()[0].id;
    let moved = store
        .reassign_trade_item(id, TradeSide::Acquired, Some(10), None, 2, 11)
        .unwrap();
    assert_eq!(moved, 2);
    record(&mut store, &[trade]);
    let trade = &store.trades().unwrap()[0];
    let lines = |list: &[read::ItemLine]| -> Vec<(Option<i64>, i64)> {
        list.iter()
            .map(|line| (line.item_id, line.quantity))
            .collect()
    };
    assert_eq!(lines(&trade.acquired), vec![(Some(10), 1), (Some(11), 2)]);
    assert_eq!(
        lines(&trade.given),
        vec![(Some(10), 1)],
        "l'autre sens n'a pas bougé"
    );
}

#[test]
fn une_classe_choisie_vaut_pour_tous_les_combats_du_personnage() {
    let mut store = store();
    record(
        &mut store,
        &[fight("f1", 1, &[("Bouftou", 1)]), fight("f2", 2, &[])],
    );
    store
        .set_class_override("Anonyme-Iop1", "cra", overlay_engine::Gender::F)
        .unwrap();
    for fight in store.fights().unwrap() {
        let ally = fight.participants.iter().find(|p| p.is_ally).unwrap();
        assert_eq!(ally.class_name.as_deref(), Some("cra"));
        assert_eq!(ally.gender, overlay_engine::Gender::F);
        let enemy = fight.participants.iter().find(|p| !p.is_ally);
        assert!(enemy.is_none_or(|enemy| enemy.gender == overlay_engine::Gender::M));
    }
    assert_eq!(
        store.ally_classes().unwrap()["Anonyme-Iop1"],
        ("cra".to_string(), overlay_engine::Gender::F)
    );
    // Un second choix remplace le premier.
    store
        .set_class_override("Anonyme-Iop1", "sram", overlay_engine::Gender::M)
        .unwrap();
    let fight = &store.fights().unwrap()[0];
    assert_eq!(fight.participants[0].class_name.as_deref(), Some("sram"));
}

#[test]
fn reattribuer_un_sort_le_fusionne_et_resiste_a_la_relecture() {
    use overlay_engine::history::{FightSpellPayload, FightSpellTurnPayload};
    let spell = |total: i64, turns: &[(i64, i64)]| FightSpellPayload {
        spell: "Flèche".to_string(),
        total,
        by_element: [("Feu".to_string(), total)].into(),
        by_turn: turns
            .iter()
            .map(|&(turn, total)| FightSpellTurnPayload {
                turn,
                total,
                by_element: [("Feu".to_string(), total)].into(),
            })
            .collect(),
    };
    let mut event = fight("f1", 1, &[("Bouftou", 1), ("Bouftou", 1)]);
    if let HistoryPayload::Fight(payload) = &mut event.payload {
        payload.participants[1].spells = vec![spell(60, &[(1, 60)])];
        payload.participants[1].damage = 60;
        payload.participants[2].spells = vec![spell(40, &[(1, 10), (2, 30)])];
        payload.participants[2].damage = 40;
    }
    let mut store = store();
    record(&mut store, std::slice::from_ref(&event));
    let id = fight_id(&store);
    assert!(store
        .reassign_spell(id, "Flèche", ("Bouftou", 0), ("Bouftou", 1))
        .unwrap());
    assert!(
        !store
            .reassign_spell(id, "Flèche", ("Bouftou", 0), ("Bouftou", 1))
            .unwrap(),
        "le sort n'est plus chez le premier"
    );
    // Relire le même combat ne défait rien.
    record(&mut store, &[event]);
    let damage = |instance: i64| {
        store.fights().unwrap()[0]
            .participants
            .iter()
            .find(|p| p.name == "Bouftou" && p.instance_index == instance)
            .unwrap()
            .damage
    };
    assert_eq!((damage(0), damage(1)), (0, 100));
    assert!(store
        .participant_spells(id, "Bouftou", 0, read::SpellColumn::Damage)
        .unwrap()
        .is_empty());
    let merged = store
        .participant_spells(id, "Bouftou", 1, read::SpellColumn::Damage)
        .unwrap();
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].total, 100);
    assert_eq!(merged[0].by_element, vec![("Feu".to_string(), 100)]);
    let turns: Vec<(i64, i64)> = merged[0]
        .by_turn
        .iter()
        .map(|turn| (turn.turn, turn.total))
        .collect();
    assert_eq!(turns, vec![(1, 70), (2, 30)]);
}
