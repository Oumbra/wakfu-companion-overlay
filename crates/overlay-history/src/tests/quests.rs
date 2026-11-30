use overlay_engine::history::quest_event;

use super::*;

const AT: i64 = 1_796_000_000_000;

#[test]
fn une_reussite_s_ecrit_une_fois_et_recoit_son_nom_plus_tard() {
    let mut store = store();
    let events = vec![
        quest_event(3874, AT, 0, None),
        quest_event(3874, AT, 1, None),
    ];
    assert_eq!(record(&mut store, &events).quests_inserted, 2);
    assert_eq!(record(&mut store, &events).quests_inserted, 0);
    // Le joueur a tranché : la même signature, avec le nom.
    record(
        &mut store,
        &[quest_event(3874, AT, 0, Some("Oumbra".to_string()))],
    );
    // Une relecture sans nom n'efface rien.
    record(&mut store, &[quest_event(3874, AT, 0, None)]);
    let tallies = store.period_quests(AT - 1, AT + 1).unwrap();
    assert_eq!(tallies.len(), 1);
    let tally = &tallies[0];
    assert_eq!(
        (tally.quest_id, tally.count, tally.unattributed),
        (3874, 2, 1)
    );
    assert_eq!(tally.characters, vec![("Oumbra".to_string(), 1)]);
}

#[test]
fn les_reussites_se_comptent_par_quete_sur_la_periode() {
    let mut store = store();
    record(
        &mut store,
        &[
            quest_event(1391, AT, 0, Some("Lux".to_string())),
            quest_event(1391, AT + 10, 0, Some("Lux".to_string())),
            quest_event(3874, AT + 20, 0, Some("Lux".to_string())),
            quest_event(3874, AT - 100_000, 0, Some("Lux".to_string())),
        ],
    );
    let tallies = store.period_quests(AT, AT + 1_000).unwrap();
    let counts: Vec<(i64, u32)> = tallies.iter().map(|t| (t.quest_id, t.count)).collect();
    assert_eq!(counts, vec![(1391, 2), (3874, 1)]);
    assert_eq!(tallies[0].characters, vec![("Lux".to_string(), 2)]);
}
