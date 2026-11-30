//! **Planches du suivi des quêtes** (2026-11-30) — le panneau en jeu dans ses états, l'onglet
//! « Suivi » des Options en mode « Quêtes », et les sections Quêtes / Exploits du Récap de
//! l'historique, sur des données fictives. Pour publication en Artifact.
//!
//! ```text
//! cargo run -p overlay-testkit --example quetes-planches -- [--icones <dossier>]
//! ```
//!
//! `--icones` : un dossier de PNG `<id>.png` (icônes d'exploits de wakassets) posés dans le magasin
//! d'icônes — sans réseau, les autres restent sur leur pictogramme de repli. Les PNG vont dans
//! `target/rendus/quetes-*.png`.

use egui_kittest::Harness;
use overlay_engine::{
    CatalogIndex, Gender, IconKind, IconRef, PendingSuccess, QuestIndex, QuestReset, QuestTracking,
};
use overlay_ui::panels::combat::{CombatMetric, CombatSide};
use overlay_ui::panels::combat_frame::CombatFrame;
use overlay_ui::panels::history::{self, HistoryContext, HistoryTab, HistoryWindowState};
use overlay_ui::panels::options_modal::{OptionsModalState, OptionsTab};
use overlay_ui::panels::quest_overlay::{QuestCharacter, QuestChrome, QuestMenuEntry, QuestView};
use overlay_ui::portraits::PortraitAtlas;
use overlay_ui::remote_icons::{RemoteIconStore, RemoteIconTextures};
use overlay_ui::render_content::{paint_content, OverlayKind, QuestContent, RenderContent};
use overlay_ui::shortcuts::ShortcutBindings;
use overlay_ui::ui_icons::UiIcons;

const LARMES: i64 = 3874;
const ALMANAX: i64 = 5259;
const NORD: i64 = 1109;
const DONJON: i64 = 1391;
const TROOL: i64 = 3461;

/// Un compte fictif de douze personnages.
const COMPTE: [(&str, &str, Gender); 12] = [
    ("Ardoise", "cra", Gender::F),
    ("Brindille", "eniripsa", Gender::F),
    ("Caillou", "iop", Gender::M),
    ("Dentelle", "sram", Gender::F),
    ("Escarbille", "feca", Gender::M),
    ("Fougère", "sadida", Gender::F),
    ("Galet", "enutrof", Gender::M),
    ("Houle", "xelor", Gender::F),
    ("Ibis", "osamodas", Gender::M),
    ("Jonc", "pandawa", Gender::M),
    ("Kaolin", "ouginak", Gender::F),
    ("Lichen", "huppermage", Gender::F),
];

fn dossier_sortie() -> std::path::PathBuf {
    let dir = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(target) => std::path::PathBuf::from(target),
        None => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
    }
    .join("rendus");
    std::fs::create_dir_all(&dir).expect("création de target/rendus");
    dir
}

fn arg(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn magasin() -> RemoteIconStore {
    let store = RemoteIconStore::empty();
    overlay_ui::quest_host::QuestRuntime::preload_icons(&store);
    // Le filtre « Tout » de l'autocomplétion : le ∞ que l'application télécharge du CDN.
    store.preload(
        &IconRef::for_all_categories(),
        include_bytes!("../fixtures/item-types/-1.png"),
    );
    if let Some(dir) = arg("--icones") {
        for entry in std::fs::read_dir(dir).expect("dossier d'icônes").flatten() {
            let path = entry.path();
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if let Ok(bytes) = std::fs::read(&path) {
                store.preload(
                    &IconRef {
                        kind: IconKind::Achievement,
                        gfx_id: id.to_string(),
                    },
                    &bytes,
                );
            }
        }
    }
    store
}

fn personnages(valides: usize) -> Vec<QuestCharacter> {
    COMPTE
        .iter()
        .enumerate()
        .map(|(i, (name, class, gender))| QuestCharacter {
            name: name.to_string(),
            class_name: class.to_string(),
            gender: *gender,
            validated: i < valides,
        })
        .collect()
}

fn planche_panneau(
    store: &RemoteIconStore,
    nom: &str,
    valides: usize,
    chrome: QuestChrome,
    pending: Option<&PendingSuccess>,
) {
    let index = QuestIndex::embedded();
    let quests = vec![
        QuestMenuEntry {
            id: LARMES,
            entry: index.get(LARMES),
            done: valides,
            total: 12,
        },
        QuestMenuEntry {
            id: ALMANAX,
            entry: index.get(ALMANAX),
            done: 12,
            total: 12,
        },
        QuestMenuEntry {
            id: NORD,
            entry: index.get(NORD),
            done: 0,
            total: 12,
        },
    ];
    if let Some(pending) = pending {
        overlay_ui::panels::quest_overlay::set_candidate_classes(
            pending.candidates.iter().filter_map(|name| {
                COMPTE
                    .iter()
                    .find(|c| c.0 == name)
                    .map(|c| (name.clone(), c.1.to_string(), c.2))
            }),
        );
    }
    let mut portraits: Option<PortraitAtlas> = None;
    let mut frame: Option<CombatFrame> = None;
    let mut icons: Option<UiIcons> = None;
    let mut combat_side = CombatSide::default();
    let mut combat_metric = CombatMetric::default();
    let mut textures = RemoteIconTextures::default();
    let catalog = CatalogIndex::default();
    let shortcuts = ShortcutBindings::default();
    let now = std::time::Instant::now();
    let characters = personnages(valides);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(
            overlay_ui::panels::quest_overlay::WIDTH + 16.0,
            if pending.is_some() { 230.0 } else { 140.0 },
        ))
        .build_ui(|ui| {
            let ctx = ui.ctx().clone();
            overlay_ui::style::apply(&ctx);
            ctx.layer_painter(egui::LayerId::background()).rect_filled(
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(4000.0, 4000.0)),
                0,
                egui::Color32::from_rgb(0x4a, 0x5a, 0x3e),
            );
            let p = portraits.get_or_insert_with(|| PortraitAtlas::load(&ctx));
            let f = frame.get_or_insert_with(|| CombatFrame::load(&ctx));
            let i = icons.get_or_insert_with(|| UiIcons::load(&ctx));
            paint_content(
                ui,
                RenderContent {
                    kind: OverlayKind::Quest,
                    fight: None,
                    portraits: p,
                    combat_frame: f,
                    icons: i,
                    avatars: None,
                    game_servers: &Default::default(),
                    combat_side: &mut combat_side,
                    combat_metric: &mut combat_metric,
                    watchlist: &[],
                    watchlist_enabled: true,
                    spells_enabled: true,
                    combat_on_right: false,
                    watchlist_selection: &mut Default::default(),
                    watchlist_completions: &Default::default(),
                    watchlist_counter_edit: None,
                    watchlist_toast: None,
                    catalog: &catalog,
                    remote_icons: store,
                    remote_icon_textures: &mut textures,
                    interactive: true,
                    shortcuts: &shortcuts,
                    now,
                    recap: &Default::default(),
                    recap_cells: Default::default(),
                    recap_chrome: Default::default(),
                    watchlist_chrome: Default::default(),
                    watchlist_base: None,
                    click_through_tip: Default::default(),
                    combat_chrome: Default::default(),
                    options: None,
                    veiled: false,
                    login: None,
                    card_settings: None,
                    history: None,
                    quest: Some(QuestContent {
                        view: QuestView {
                            quests: quests.clone(),
                            current: 0,
                            characters: characters.clone(),
                            pending,
                            pending_deferred: false,
                        },
                        chrome,
                    }),
                },
            );
        });
    harness.run();
    let image = harness.render().expect("rendu du panneau");
    let out = dossier_sortie().join(format!("quetes-panneau-{nom}.png"));
    image.save(&out).expect("écriture du PNG");
    println!("{}", out.display());
}

fn planche_options(store: &RemoteIconStore, tab: OptionsTab, nom: &str) {
    let mut draft = QuestTracking::default();
    draft.track(LARMES, QuestReset::Daily);
    draft.track(ALMANAX, QuestReset::Daily);
    draft.track(NORD, QuestReset::Never);
    draft.track(DONJON, QuestReset::Weekly);
    let at = overlay_engine::log_time::now_ms();
    let names: Vec<String> = (0..62).map(|i| format!("Perso {i:02}")).collect();
    if let Some(q) = draft.find_mut(LARMES) {
        for name in names.iter().take(31) {
            q.set_validated(name, true, at);
        }
    }
    if let Some(q) = draft.find_mut(DONJON) {
        for name in &names {
            q.set_validated(name, true, at);
        }
    }
    let mut state = OptionsModalState {
        tab,
        quest_draft: draft,
        quest_characters: names,
        ..Default::default()
    };
    state.suivi.suivi_mode = overlay_ui::panels::suivi_tab::SuiviMode::Quests;
    state.suivi.quetes.search = "frigost".to_string();
    state.suivi.quetes.preview_open = true;
    state.suivi.quetes.expanded = Some(LARMES);
    state.suivi_draft = Some(Vec::new());

    let mut portraits: Option<PortraitAtlas> = None;
    let mut frame: Option<CombatFrame> = None;
    let mut icons: Option<UiIcons> = None;
    let mut combat_side = CombatSide::default();
    let mut combat_metric = CombatMetric::default();
    let mut textures = RemoteIconTextures::default();
    let catalog = CatalogIndex::default();
    let shortcuts = ShortcutBindings::default();
    let now = std::time::Instant::now();
    let size = overlay_ui::panels::options_modal::WINDOW_SIZE;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(size.0, size.1 + 900.0))
        .build_ui(|ui| {
            let ctx = ui.ctx().clone();
            overlay_ui::style::apply(&ctx);
            ui.style_mut().visuals.text_cursor.blink = false;
            let p = portraits.get_or_insert_with(|| PortraitAtlas::load(&ctx));
            let f = frame.get_or_insert_with(|| CombatFrame::load(&ctx));
            let i = icons.get_or_insert_with(|| UiIcons::load(&ctx));
            paint_content(
                ui,
                RenderContent {
                    kind: OverlayKind::Options,
                    fight: None,
                    portraits: p,
                    combat_frame: f,
                    icons: i,
                    avatars: None,
                    game_servers: &Default::default(),
                    combat_side: &mut combat_side,
                    combat_metric: &mut combat_metric,
                    watchlist: &[],
                    watchlist_enabled: true,
                    spells_enabled: true,
                    combat_on_right: false,
                    watchlist_selection: &mut Default::default(),
                    watchlist_completions: &Default::default(),
                    watchlist_counter_edit: None,
                    watchlist_toast: None,
                    catalog: &catalog,
                    remote_icons: store,
                    remote_icon_textures: &mut textures,
                    interactive: true,
                    shortcuts: &shortcuts,
                    now,
                    recap: &Default::default(),
                    recap_cells: Default::default(),
                    recap_chrome: Default::default(),
                    watchlist_chrome: Default::default(),
                    watchlist_base: None,
                    click_through_tip: Default::default(),
                    combat_chrome: Default::default(),
                    options: Some(&mut state),
                    veiled: false,
                    login: None,
                    card_settings: None,
                    history: None,
                    quest: None,
                },
            );
        });
    harness.run();
    let image = harness.render().expect("rendu des Options");
    let out = dossier_sortie().join(format!("quetes-options-{nom}.png"));
    image.save(&out).expect("écriture du PNG");
    println!("{}", out.display());
}

/// Le Récap, ses personnages répartis sur `accounts` comptes : deux côte à côte, trois en groupes
/// repliables (section Expérience, 2026-11-30).
fn planche_recap(store_icons: &RemoteIconStore, accounts: usize, nom: &str) {
    let path = std::env::temp_dir().join(format!("quetes-planches-{}.sqlite3", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut store = overlay_history::HistoryStore::open(&path).expect("base temporaire");
    let catalog = CatalogIndex::default();
    let dungeons = overlay_engine::DungeonIndex::default();
    let now = overlay_engine::log_time::now_ms() - 60_000;
    let mut events = Vec::new();
    let mut push = |id: i64, names: &[Option<&str>], at: i64| {
        for (ordinal, name) in names.iter().enumerate() {
            events.push(overlay_engine::quest_event(
                id,
                at,
                ordinal as u32,
                name.map(str::to_string),
            ));
        }
    };
    let a = |i: usize| Some(COMPTE[i].0);
    push(
        LARMES,
        &[a(0), a(1), a(2), a(3), a(4), a(5)],
        now - 5_000_000,
    );
    push(
        LARMES,
        &[a(0), a(1), a(2), a(3), a(4), a(5)],
        now - 1_000_000,
    );
    push(ALMANAX, &[a(6), a(7), a(8)], now - 2_000_000);
    push(ALMANAX, &[None, None, None], now - 3_000_000);
    push(NORD, &[None], now - 4_000_000);
    push(TROOL, &[a(0), a(1), a(2)], now - 500_000);
    push(DONJON, &[a(9), a(10)], now - 600_000);
    store
        .record(
            &events,
            overlay_history::Referentiels {
                catalog: &catalog,
                dungeons: &dungeons,
            },
        )
        .expect("écriture des réussites");
    // Un combat fictif : les douze personnages y gagnent chacun une part d'XP différente.
    let mut sql = format!(
        "INSERT INTO fights (id, signature, started_at, won, xp_gained, fight_type)
         VALUES (900001, 'planche-xp', {}, 1, 0, 'FAMILY_NONE');",
        now - 700_000
    );
    for (index, (name, class, _)) in COMPTE.iter().enumerate() {
        sql.push_str(&format!(
            "INSERT INTO fight_participants (fight_id, name, instance_index, side, class_name, xp_gained)
             VALUES (900001, '{name}', {index}, 'ally', '{class}', {});",
            1_250_000 - index as i64 * 97_000
        ));
    }
    sql.push_str(
        "INSERT INTO fight_participants (fight_id, name, instance_index, side)
         VALUES (900001, 'Bouftou', 50, 'enemy');",
    );
    store
        .connection()
        .execute_batch(&sql)
        .expect("écriture du combat fictif");

    let mut state = HistoryWindowState::new(HistoryTab::Recap);
    let mut textures = RemoteIconTextures::default();
    let per_account = COMPTE.len().div_ceil(accounts);
    let labels = ["", "Secondaire", "Mules"];
    let roster_value = overlay_engine::Roster {
        accounts: COMPTE
            .chunks(per_account)
            .zip(labels)
            .map(|(chunk, label)| {
                let mut account = overlay_engine::RosterAccount::new(label, None);
                account.is_default = label.is_empty();
                account.characters = chunk
                    .iter()
                    .map(|(name, class, gender)| overlay_engine::RosterCharacter {
                        name: name.to_string(),
                        class_name: class.to_string(),
                        gender: *gender,
                    })
                    .collect();
                account
            })
            .collect(),
    }
    .settings_value();
    let roster = overlay_engine::RosterIndex::from_settings_json(
        &serde_json::json!({ "roster": roster_value }),
    );
    let today = chrono::Local::now().date_naive();
    let mut portraits: Option<PortraitAtlas> = None;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1100.0, 1700.0))
        .build_ui(|ui| {
            overlay_ui::style::apply(ui.ctx());
            let p = portraits.get_or_insert_with(|| PortraitAtlas::load(ui.ctx()));
            let ctx = HistoryContext {
                store: Some(&store),
                catalog: &catalog,
                dungeons: &dungeons,
                portraits: Some(p),
                avatars: None,
                remote_icons: store_icons,
                roster: Some(&roster),
                today,
            };
            let _ = history::show(ui, &mut state, &ctx, &mut textures);
        });
    harness.run();
    let image = harness.render().expect("rendu du Récap");
    let out = dossier_sortie().join(format!("quetes-recap-{nom}.png"));
    image.save(&out).expect("écriture du PNG");
    println!("{}", out.display());
    drop(harness);
    drop(store);
    let _ = std::fs::remove_file(&path);
}

fn main() {
    overlay_ui::build_info::freeze_for_snapshots();
    let store = magasin();
    let unlocked = QuestChrome {
        locked: false,
        compact: false,
        moved: true,
    };
    let locked = QuestChrome {
        locked: true,
        compact: false,
        moved: false,
    };
    planche_panneau(&store, "en-cours", 2, unlocked, None);
    planche_panneau(&store, "personne", 0, locked, None);
    planche_panneau(&store, "tous", 12, locked, None);
    planche_panneau(
        &store,
        "compact",
        4,
        QuestChrome {
            compact: true,
            ..locked
        },
        None,
    );
    let pending = PendingSuccess {
        at: 0,
        count: 2,
        candidates: COMPTE.iter().take(5).map(|c| c.0.to_string()).collect(),
    };
    planche_panneau(&store, "choix", 2, locked, Some(&pending));
    planche_options(&store, OptionsTab::Suivi, "suivi");
    planche_options(&store, OptionsTab::Parametres, "parametres");
    planche_recap(&store, 2, "2-comptes");
    planche_recap(&store, 3, "3-comptes");
}
