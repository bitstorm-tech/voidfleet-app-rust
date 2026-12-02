use std::path::Path;
use std::sync::Once;

use voidfleet_core::admirals::{AdmiralId, Station};
use voidfleet_core::battle::{
    Battle, BattleResult, BattleSetup, Encounter, Enemy, RuleError, Target,
};
use voidfleet_core::board::{EnemySlot, Row};
use voidfleet_core::cards::{CardId, CardTarget, DeckCard, starter_deck};
use voidfleet_core::data::{Data, Step, install};
use voidfleet_core::enemies::{Action, EnemyId, Unit};
use voidfleet_core::events::{
    BattleEvent, Breakdown, DestroyCause, IdleReason, MissReason, UnitRef,
};

const MID: [bool; 3] = [false, true, false];

/// Die Tests rechnen mit festen Prüfwerten aus `tests/data/` (dem Entwurf vom Anfang), nicht mit `assets/data/`:
/// So prüfen sie die Mechanik und halten, wenn sich die Zahlen des Spiels ändern.
fn fixture() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data"));
        install(Data::load(dir).expect("Prüfwerte")).expect("Prüfwerte gültig");
    });
}

fn battle(admiral: AdmiralId, units: &[(EnemyId, Row, usize)]) -> Battle {
    fixture();
    let mut encounter = Encounter::default();
    for &(id, row, column) in units {
        match row {
            Row::Front => encounter.front[column] = Some(id.into()),
            Row::Back => encounter.back[column] = Some(id.into()),
        }
    }
    Battle::new(
        BattleSetup {
            admiral,
            hull: admiral.hull(),
            max_hull: admiral.hull(),
            deck: starter_deck(admiral),
            modules: vec![],
            emergency_generator_available: false,
            encounter,
        },
        7,
    )
}

fn give(b: &mut Battle, cards: &[CardId]) {
    b.hand = cards.iter().map(|&c| DeckCard::new(c)).collect();
}

fn uid(b: &Battle, id: EnemyId) -> u32 {
    b.enemies.iter().find(|e| e.id == id).expect("steht").uid
}

fn unit(b: &mut Battle, id: EnemyId) -> &mut Enemy {
    b.enemies.iter_mut().find(|e| e.id == id).expect("steht")
}

fn play(b: &mut Battle, card: CardId, target: Target) -> Vec<BattleEvent> {
    let i = b
        .hand
        .iter()
        .position(|c| c.id == card)
        .expect("auf der Hand");
    b.play_card(i, target).expect("spielbar")
}

/// Die Rechnungen aller Treffer auf `target`.
fn hits_on(events: &[BattleEvent], target: UnitRef) -> Vec<Breakdown> {
    events
        .iter()
        .filter_map(|e| match e {
            BattleEvent::Hit {
                target: t,
                breakdown,
                ..
            } if same(*t, target) => Some(*breakdown),
            _ => None,
        })
        .collect()
}

fn same(a: UnitRef, b: UnitRef) -> bool {
    match (a, b) {
        (UnitRef::Enemy { uid: a, .. }, UnitRef::Enemy { uid: b, .. }) => a == b,
        _ => a == b,
    }
}

fn enemy_ref(uid: u32) -> UnitRef {
    UnitRef::Enemy {
        uid,
        id: EnemyId::Raiders,
        slot: EnemySlot::new(Row::Front, 0),
    }
}

/// `docs/beispielrunde.md`: Runde 5, Vanguard 38/50 mit Vorstoß +2, Belagerer aufgeladen, Plünderer hinten links.
fn example_round() -> Battle {
    let mut b = battle(
        AdmiralId::Vance,
        &[
            (EnemyId::Besieger, Row::Front, 1),
            (EnemyId::Raiders, Row::Back, 0),
        ],
    );
    b.round = 5;
    b.flagship.hull = 38;
    b.flagship.momentum = 2;
    give(
        &mut b,
        &[
            CardId::Torpedo,
            CardId::Torpedo,
            CardId::EmergencyShields,
            CardId::Overcharge,
            CardId::Scavenge,
        ],
    );
    let besieger = unit(&mut b, EnemyId::Besieger);
    besieger.hull = 22;
    besieger.charged = true;
    besieger.intents = [Action::ColumnFire { columns: MID }, Action::Shields(10)];
    besieger.step = 6;
    b
}

/// Eine Einheit kämpft mit den Werten aus der Karte, ohne Zuschlag je Sektor: Hülle, ATK, Panzerung und ihr Muster.
/// Ruft sie Verstärkung, kommt die gerufene Einheit mit den Werten, die im Ruf stehen.
#[test]
fn unit_values() {
    fixture();
    let called = Unit {
        hull: 3,
        attack: 9,
        pattern: vec![Step::Charge],
        ..EnemyId::Raiders.into()
    };
    let mut encounter = Encounter::default();
    encounter.front[1] = Some(Unit {
        id: EnemyId::Carrier,
        hull: 20,
        attack: 5,
        armor: 3,
        pattern: vec![Step::Evade, Step::Call(called), Step::ColumnFire(3)],
    });
    let admiral = AdmiralId::Osei;
    let mut b = Battle::new(
        BattleSetup {
            admiral,
            hull: admiral.hull(),
            max_hull: admiral.hull(),
            deck: starter_deck(admiral),
            modules: vec![],
            emergency_generator_available: false,
            encounter,
        },
        7,
    );
    let carrier = uid(&b, EnemyId::Carrier);
    let enemy = b.enemy(carrier).unwrap();
    assert_eq!((enemy.max_hull, enemy.armor), (20, 3));
    assert_eq!(b.enemy_attack(enemy), 5);
    let actions = b.announced(carrier).map(|intent| intent.action);
    assert_eq!(actions, [Action::Evade, Action::Call(EnemyId::Raiders)]);
    b.end_turn();
    let actions = b.announced(carrier).map(|intent| intent.action);
    let all = [true; 3];
    assert_eq!(
        actions,
        [
            Action::Call(EnemyId::Raiders),
            Action::ColumnFire { columns: all }
        ]
    );
    b.end_turn();
    let raiders = b
        .enemies
        .iter()
        .find(|e| e.id == EnemyId::Raiders)
        .expect("gerufen");
    assert_eq!(
        (raiders.max_hull, raiders.attack, &raiders.pattern),
        (3, 9, &vec![Step::Charge])
    );
}

#[test]
fn example_round_hammer() {
    let mut b = example_round();
    let besieger = uid(&b, EnemyId::Besieger);
    let raiders = uid(&b, EnemyId::Raiders);
    assert_eq!(b.points, 3);
    assert_eq!(b.flagship_attack(), 13);
    assert_eq!(b.announced(besieger)[0].damage, 16);
    assert_eq!(b.announced(raiders)[0].action, Action::Fire);
    assert_eq!(b.announced(raiders)[0].damage, 2);
    assert!(!b.covered(raiders));

    play(&mut b, CardId::Overcharge, Target::None);
    let events = play(&mut b, CardId::Torpedo, Target::Enemy(besieger));
    let torpedo = hits_on(&events, enemy_ref(besieger))[0];
    assert_eq!((torpedo.base, torpedo.armor, torpedo.hull), (6, 2, 4));
    assert_eq!(b.enemy(besieger).unwrap().hull, 18);

    let preview = b
        .preview_station(Station::Admiral, Target::Enemy(besieger))
        .unwrap();
    let mut events = b
        .run_station(Station::Admiral, Target::Enemy(besieger))
        .unwrap();
    let focus = hits_on(&events, enemy_ref(besieger));
    assert_eq!(
        preview.iter().map(|h| h.breakdown).collect::<Vec<_>>(),
        focus
    );
    assert_eq!(
        (
            focus[0].base,
            focus[0].armor,
            focus[0].hull,
            focus[0].lethal
        ),
        (20, 2, 18, true)
    );
    assert!(b.enemy(besieger).is_none());
    assert_eq!(b.kills, 1);
    events.extend(b.end_turn());
    assert!(events.contains(&BattleEvent::SelfDamage {
        amount: 3,
        after: voidfleet_core::events::UnitStats {
            hull: 35,
            shield: 0
        }
    }));
    let plunder = hits_on(&events, UnitRef::Flagship);
    assert_eq!((plunder[0].base, plunder[0].hull), (4, 4));
    assert_eq!(b.flagship.hull, 31);
    assert_eq!(b.flagship.momentum, 3);
    assert_eq!(b.enemy(raiders).unwrap().intents[0], Action::Fire);
    assert_eq!((b.round, b.result), (6, None));
}

#[test]
fn example_round_safe() {
    let mut b = example_round();
    let besieger = uid(&b, EnemyId::Besieger);
    play(&mut b, CardId::Torpedo, Target::Enemy(besieger));
    play(&mut b, CardId::EmergencyShields, Target::None);
    let mut events = b.run_station(Station::Maneuver, Target::Column(0)).unwrap();
    events.extend(b.end_turn());
    assert!(events.contains(&BattleEvent::Maneuvered { from: 1, to: 0 }));
    assert!(events.iter().any(|e| matches!(
        e,
        BattleEvent::Missed {
            reason: MissReason::Maneuvered,
            source: UnitRef::Enemy {
                id: EnemyId::Besieger,
                ..
            }
        }
    )));
    let plunder = hits_on(&events, UnitRef::Flagship);
    assert_eq!((plunder[0].shielded, plunder[0].hull), (2, 0));
    assert_eq!(
        (b.flagship.hull, b.flagship.momentum, b.flagship.column),
        (38, 0, 0)
    );
    let besieger = b.enemy(besieger).unwrap();
    assert_eq!((besieger.hull, besieger.charged), (18, false));
    assert_eq!(besieger.intents[0], Action::Shields(10));
}

#[test]
fn damage_order_with_evade_cover_shield_and_armor() {
    let mut b = battle(
        AdmiralId::Vance,
        &[
            (EnemyId::GuardCruiser, Row::Front, 0),
            (EnemyId::Besieger, Row::Back, 0),
        ],
    );
    let besieger = uid(&b, EnemyId::Besieger);
    let cruiser = uid(&b, EnemyId::GuardCruiser);
    unit(&mut b, EnemyId::Besieger).intents[0] = Action::Evade;
    unit(&mut b, EnemyId::Besieger).shield = 1;
    unit(&mut b, EnemyId::GuardCruiser).shield = 2;
    assert!(b.covered(besieger));
    let preview = b
        .preview_station(Station::Weapons, Target::Enemy(besieger))
        .unwrap();
    let events = b
        .run_station(Station::Weapons, Target::Enemy(besieger))
        .unwrap();
    // 11, ausgewichen −5, gedeckt: 3 an den Wachkreuzer, Schild 1, Panzerung −2, Hülle 0.
    let expected = Breakdown {
        base: 11,
        evaded: 5,
        armor: 2,
        covered: Some((cruiser, 3)),
        marked: 0,
        shielded: 1,
        countermeasures: 0,
        hull: 0,
        lethal: false,
    };
    assert_eq!(hits_on(&events, enemy_ref(besieger)), vec![expected]);
    let front = hits_on(&events, enemy_ref(cruiser))[0];
    assert_eq!((front.base, front.shielded, front.hull), (3, 2, 1));
    assert_eq!(preview.len(), 2);
    assert_eq!(preview[0].breakdown, expected);
    assert_eq!(preview[1].breakdown, front);
    assert_eq!(b.enemy(besieger).unwrap().hull, 30);
}

#[test]
fn burn_and_burned_out() {
    let mut b = battle(AdmiralId::Vance, &[(EnemyId::GuardCruiser, Row::Front, 0)]);
    let cruiser = uid(&b, EnemyId::GuardCruiser);
    b.flagship.burning = true;
    let mut events = b
        .run_station(Station::Weapons, Target::Enemy(cruiser))
        .unwrap();
    events.extend(b.end_turn());
    assert!(
        events
            .iter()
            .any(|e| matches!(e, BattleEvent::Ignited { .. }))
    );
    assert_eq!(b.enemy(cruiser).unwrap().hull, 16 - 11 - 2);
    assert_eq!(b.flagship.hull, 50 - 4 - 2);

    unit(&mut b, EnemyId::GuardCruiser).hull = 2;
    let mut events = b.run_station(Station::DamageControl, Target::None).unwrap();
    events.extend(b.end_turn());
    assert!(events.contains(&BattleEvent::Extinguished {
        target: UnitRef::Flagship
    }));
    assert!(events.iter().any(|e| matches!(
        e,
        BattleEvent::Destroyed {
            cause: DestroyCause::BurnedOut,
            ..
        }
    )));
    assert_eq!(b.result, Some(BattleResult::Won));
}

/// Schadenskontrolle und Reparaturtrupp geben je Gefecht zusammen höchstens `repair_limit` Hülle zurück; gelöscht
/// wird weiter.
#[test]
fn repair_limit() {
    let limit = voidfleet_core::data::rules().battle.repair_limit;
    let mut b = battle(AdmiralId::Osei, &[(EnemyId::Spotter, Row::Front, 0)]);
    b.flagship.hull = 1;
    b.flagship.repaired = limit - 1;
    b.flagship.burning = true;
    let events = b.run_station(Station::DamageControl, Target::None).unwrap();
    assert_eq!((b.flagship.hull, b.flagship.repaired), (2, limit));
    assert!(!b.flagship.burning);
    assert!(events.contains(&BattleEvent::Healed {
        target: UnitRef::Flagship,
        amount: 1,
        after: b.flagship.stats(),
    }));
    give(&mut b, &[CardId::RepairCrew]);
    play(&mut b, CardId::RepairCrew, Target::None);
    assert_eq!(b.flagship.hull, 2);
}

#[test]
fn reyes_plasma_and_ember() {
    let mut b = battle(AdmiralId::Reyes, &[(EnemyId::Besieger, Row::Front, 0)]);
    let besieger = uid(&b, EnemyId::Besieger);
    b.run_station(Station::Weapons, Target::Enemy(besieger))
        .unwrap();
    b.end_turn();
    assert!(b.enemy(besieger).unwrap().burning);
    assert_eq!(b.enemy(besieger).unwrap().hull, 30 - 7 - 3);
}

#[test]
fn emergency_halves_attack_and_ends_evade() {
    let mut b = battle(AdmiralId::Vance, &[(EnemyId::GuardCruiser, Row::Front, 0)]);
    let cruiser = uid(&b, EnemyId::GuardCruiser);
    let enemy = unit(&mut b, EnemyId::GuardCruiser);
    enemy.hull = 4;
    let enemy = b.enemy(cruiser).unwrap().clone();
    assert_eq!(b.enemy_attack(&enemy), 2);
    assert_eq!(b.announced(cruiser)[0].damage, 2);
    let enemy = unit(&mut b, EnemyId::GuardCruiser);
    enemy.intents[0] = Action::Evade;
    assert!(enemy.emergency() && !enemy.is_evading());

    b.flagship.hull = 12;
    assert_eq!(b.flagship_attack(), 6);
    assert_eq!(
        b.station_open(Station::Admiral),
        Err(RuleError::AdmiralStationInEmergency)
    );
    let hit = b
        .preview_station(Station::Weapons, Target::Enemy(cruiser))
        .unwrap()[0]
        .breakdown;
    assert_eq!((hit.base, hit.evaded, hit.lethal), (6, 0, true));
}

#[test]
fn counterfire_and_hold_the_line() {
    let mut b = battle(AdmiralId::Osei, &[(EnemyId::GuardCruiser, Row::Front, 1)]);
    let cruiser = uid(&b, EnemyId::GuardCruiser);
    give(&mut b, &[CardId::HoldTheLine]);
    b.run_station(Station::Admiral, Target::None).unwrap();
    play(&mut b, CardId::HoldTheLine, Target::None);
    let events = b.end_turn();
    assert_eq!(hits_on(&events, UnitRef::Flagship)[0].shielded, 4);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, BattleEvent::Counterfire { amount: 3, .. }))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, BattleEvent::HoldTheLine { amount: 2, .. }))
    );
    assert_eq!(b.enemy(cruiser).unwrap().hull, 11);
    assert_eq!(b.flagship.hull, 70);
}

#[test]
fn micro_jump() {
    let mut b = battle(
        AdmiralId::Kerr,
        &[
            (EnemyId::GuardCruiser, Row::Front, 0),
            (EnemyId::TorpedoWing, Row::Front, 1),
        ],
    );
    give(&mut b, &[CardId::MicroJump]);
    // Der Kurzsprung ersetzt die Station: Nach einer Station ist er nicht mehr spielbar, nach ihm läuft keine.
    let mut fired = b.clone();
    let cruiser = Target::Enemy(uid(&b, EnemyId::GuardCruiser));
    fired.run_station(Station::Weapons, cruiser).unwrap();
    assert_eq!(
        fired.play_card(0, Target::None),
        Err(RuleError::StationUsed)
    );
    let events = play(&mut b, CardId::MicroJump, Target::None);
    assert!(events.contains(&BattleEvent::Jumped));
    assert_eq!(b.station_open(Station::Shields), Err(RuleError::Jumped));
    // Einmal je Gefecht: Die Karte kommt nicht auf den Ablagestapel.
    assert_eq!(b.spent, [DeckCard::new(CardId::MicroJump)]);
    assert!(b.discard_pile.is_empty());
    let events = b.end_turn();
    let misses = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                BattleEvent::Missed {
                    reason: MissReason::Jumped,
                    ..
                }
            )
        })
        .count();
    assert_eq!(misses, 2);
    assert!(events.contains(&BattleEvent::Returned));
    assert_eq!((b.flagship.hull, b.flagship.jumped), (56, false));
}

#[test]
fn station_targets_like_cards() {
    let mut b = battle(AdmiralId::Kerr, &[(EnemyId::Besieger, Row::Front, 0)]);
    let besieger = uid(&b, EnemyId::Besieger);
    assert_eq!(b.station_target(Station::Admiral), CardTarget::Enemy);
    for (station, target) in [
        (Station::Weapons, Target::None),
        (Station::Weapons, Target::Column(0)),
        (Station::Weapons, Target::Enemy(99)),
        (Station::Maneuver, Target::Column(1)),
        (Station::Maneuver, Target::Column(3)),
        (Station::Shields, Target::Enemy(besieger)),
    ] {
        assert_eq!(
            b.run_station(station, target),
            Err(RuleError::TargetInvalid)
        );
    }
    assert!(b.flagship.stations_used.is_empty());
    b.run_station(Station::Maneuver, Target::Column(2)).unwrap();
    assert_eq!(b.flagship.column, 2);
}

#[test]
fn stations_once_per_slot_and_red_alert() {
    let mut b = battle(AdmiralId::Vance, &[(EnemyId::Besieger, Row::Front, 0)]);
    b.run_station(Station::Weapons, Target::Enemy(uid(&b, EnemyId::Besieger)))
        .unwrap();
    assert_eq!(
        b.station_open(Station::Weapons),
        Err(RuleError::StationUsed)
    );
    assert_eq!(
        b.station_open(Station::Shields),
        Err(RuleError::NoStationSlot)
    );
    give(&mut b, &[CardId::RedAlert]);
    play(&mut b, CardId::RedAlert, Target::None);
    let events = b.run_station(Station::Shields, Target::None).unwrap();
    assert_eq!(
        events[0],
        BattleEvent::StationTriggered {
            station: Station::Shields
        }
    );
    assert_eq!(
        b.flagship.stations_used,
        [Station::Weapons, Station::Shields]
    );
    assert_eq!(
        b.station_open(Station::DamageControl),
        Err(RuleError::NoStationSlot)
    );
    b.end_turn();
    assert_eq!(b.flagship.momentum, 0);
    assert_eq!(
        (b.flagship.stations_used.len(), b.flagship.station_slots),
        (0, 1)
    );
    assert_eq!(b.station_open(Station::Weapons), Ok(()));
}

#[test]
fn end_turn_runs_no_station() {
    let mut b = battle(AdmiralId::Vance, &[(EnemyId::GuardCruiser, Row::Front, 0)]);
    let cruiser = uid(&b, EnemyId::GuardCruiser);
    let events = b.end_turn();
    assert!(hits_on(&events, enemy_ref(cruiser)).is_empty());
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, BattleEvent::StationTriggered { .. }))
    );
    assert_eq!(b.enemy(cruiser).unwrap().hull, 16);
    // Die Station wirkt sofort beim Auslösen.
    let events = b
        .run_station(Station::Weapons, Target::Enemy(cruiser))
        .unwrap();
    assert_eq!(hits_on(&events, enemy_ref(cruiser))[0].hull, 11);
    assert_eq!(b.enemy(cruiser).unwrap().hull, 5);
}

#[test]
fn order_matters() {
    // Schuss bringt den Wachkreuzer in den Notfall, Gnadenstoß danach trifft mit dem Zuschlag.
    let mut b = battle(AdmiralId::Vance, &[(EnemyId::GuardCruiser, Row::Front, 0)]);
    let cruiser = uid(&b, EnemyId::GuardCruiser);
    unit(&mut b, EnemyId::GuardCruiser).hull = 12;
    give(&mut b, &[CardId::CoupDeGrace]);
    let before = b.preview_card(0, Target::Enemy(cruiser)).unwrap()[0]
        .breakdown
        .base;
    b.run_station(Station::Weapons, Target::Enemy(cruiser))
        .unwrap();
    assert!(b.enemy(cruiser).unwrap().emergency());
    let after = b.preview_card(0, Target::Enemy(cruiser)).unwrap()[0]
        .breakdown
        .base;
    assert_eq!(after - before, CardId::CoupDeGrace.extra(false));

    // Energiestoß nach dem Schuss ändert ihn nicht mehr, davor schon.
    let shot = |boost_first: bool| {
        let mut b = battle(AdmiralId::Vance, &[(EnemyId::Besieger, Row::Front, 0)]);
        let besieger = uid(&b, EnemyId::Besieger);
        give(&mut b, &[CardId::PowerSurge]);
        if boost_first {
            play(&mut b, CardId::PowerSurge, Target::None);
        }
        let base = hits_on(
            &b.run_station(Station::Weapons, Target::Enemy(besieger))
                .unwrap(),
            enemy_ref(besieger),
        )[0]
        .base;
        if !boost_first {
            play(&mut b, CardId::PowerSurge, Target::None);
        }
        (base, b.enemy(besieger).unwrap().hull)
    };
    let (late, late_hull) = shot(false);
    let (early, early_hull) = shot(true);
    assert_eq!(late, 11);
    assert!(early > late && early_hull < late_hull);
}

#[test]
fn stasis_delays_intent_and_keeps_charge() {
    let mut b = battle(AdmiralId::Kerr, &[(EnemyId::Besieger, Row::Front, 1)]);
    let besieger = uid(&b, EnemyId::Besieger);
    let enemy = unit(&mut b, EnemyId::Besieger);
    enemy.charged = true;
    enemy.intents = [Action::ColumnFire { columns: MID }, Action::Shields(10)];
    enemy.step = 3;
    b.run_station(Station::Admiral, Target::Enemy(besieger))
        .unwrap();
    let events = b.end_turn();
    assert!(events.iter().any(|e| matches!(
        e,
        BattleEvent::Idle {
            reason: IdleReason::Stasis,
            ..
        }
    )));
    assert_eq!(b.flagship.hull, 56);
    let enemy = b.enemy(besieger).unwrap();
    assert!(enemy.charged);
    assert_eq!(
        enemy.intents,
        [Action::ColumnFire { columns: MID }, Action::Shields(10)]
    );
    assert_eq!(b.announced(besieger)[0].damage, 16);
    // Der Stillstand lädt eine Runde nach und läuft in der Runde darauf wieder.
    assert_eq!(
        b.station_open(Station::Admiral),
        Err(RuleError::StasisRecharging)
    );
    b.end_turn();
    assert_eq!(b.station_open(Station::Admiral), Ok(()));
}

#[test]
fn follow_up() {
    let mut b = battle(
        AdmiralId::Reyes,
        &[
            (EnemyId::GuardCruiser, Row::Front, 0),
            (EnemyId::Raiders, Row::Front, 1),
            (EnemyId::PlasmaCruiser, Row::Front, 2),
        ],
    );
    let cruiser = uid(&b, EnemyId::GuardCruiser);
    unit(&mut b, EnemyId::GuardCruiser).burning = true;
    unit(&mut b, EnemyId::Raiders).burning = true;
    give(&mut b, &[CardId::Firebomb, CardId::Firebomb]);
    // Vor dem Auslösen kein Bonus.
    let before = b.preview_card(0, Target::Enemy(cruiser)).unwrap()[0]
        .breakdown
        .base;
    let hits = b.preview_station(Station::Admiral, Target::None).unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!((hits[0].breakdown.hull, hits[1].breakdown.hull), (6, 6));
    b.run_station(Station::Admiral, Target::None).unwrap();
    assert_eq!(b.enemy(cruiser).unwrap().hull, 10);
    play(&mut b, CardId::Firebomb, Target::Enemy(cruiser));
    // Nach dem Auslösen +2 auf brennende Ziele.
    assert_eq!(before, 2);
    assert_eq!(b.enemy(cruiser).unwrap().hull, 10 - 4);
}

#[test]
fn carrier_calls_reinforcement() {
    let mut b = battle(AdmiralId::Osei, &[(EnemyId::Carrier, Row::Front, 1)]);
    b.end_turn();
    let events = b.end_turn();
    assert!(events.iter().any(|e| matches!(
        e,
        BattleEvent::EnemyAction {
            action: Action::Call(EnemyId::Raiders),
            ..
        }
    )));
    // Gerufen trifft sie im selben Gegnerzug ein und steht in der nächsten Runde.
    assert!(
        events
            .iter()
            .any(|e| matches!(e, BattleEvent::Arrived { .. }))
    );
    assert_eq!(b.enemies.len(), 2);
    assert_eq!(
        unit(&mut b, EnemyId::Raiders).slot,
        EnemySlot::new(Row::Front, 0)
    );
}

#[test]
fn fireship_rams_and_vanishes() {
    let mut b = battle(AdmiralId::Osei, &[(EnemyId::Fireship, Row::Front, 0)]);
    b.end_turn();
    b.end_turn();
    assert_eq!(b.enemies[0].intents[0], Action::Ram);
    assert_eq!(b.announced(b.enemies[0].uid)[0].damage, 10);
    let events = b.end_turn();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, BattleEvent::FireshipSpent { .. }))
    );
    assert_eq!(b.flagship.hull, 60);
    assert_eq!((b.result, b.kills), (Some(BattleResult::Won), 0));
}

#[test]
fn warden_fires_on_two_columns() {
    let mut b = battle(AdmiralId::Osei, &[(EnemyId::Warden, Row::Back, 1)]);
    let warden = uid(&b, EnemyId::Warden);
    b.end_turn();
    let columns = [true, true, false];
    assert_eq!(
        b.announced(warden)[1].action,
        Action::ColumnFire { columns }
    );
    assert_eq!(b.announced(warden)[1].damage, 30);
    b.end_turn();
    assert_eq!(b.announced(warden)[0].damage, 30);
    b.run_station(Station::Maneuver, Target::Column(0)).unwrap();
    let events = b.end_turn();
    assert_eq!(hits_on(&events, UnitRef::Flagship)[0].hull, 30);
    assert_eq!(b.flagship.hull, 40);
    assert_eq!(b.enemy(warden).unwrap().intents[0], Action::Shields(15));
}

#[test]
fn scrap_king_cannibalizes() {
    let mut b = battle(
        AdmiralId::Vance,
        &[
            (EnemyId::Raiders, Row::Front, 0),
            (EnemyId::ScrapKing, Row::Front, 1),
        ],
    );
    let raiders = uid(&b, EnemyId::Raiders);
    // Bei voller Hülle wird kein leeres Kannibalisieren-Ereignis ausgelöst.
    let preview_full = b
        .preview_station_events(Station::Weapons, Target::Enemy(raiders))
        .unwrap();
    assert!(
        !preview_full
            .iter()
            .any(|e| matches!(e, BattleEvent::Cannibalized { .. }))
    );

    unit(&mut b, EnemyId::ScrapKing).hull = 40;
    let preview = b
        .preview_station_events(Station::Weapons, Target::Enemy(raiders))
        .unwrap();
    assert!(
        preview
            .iter()
            .any(|e| matches!(e, BattleEvent::Cannibalized { amount: 8, .. }))
    );
    let events = b
        .run_station(Station::Weapons, Target::Enemy(raiders))
        .unwrap();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, BattleEvent::Cannibalized { amount: 8, .. }))
    );
}

#[test]
fn warden_is_immovable() {
    let mut b = battle(AdmiralId::Kerr, &[(EnemyId::Warden, Row::Back, 1)]);
    let warden = uid(&b, EnemyId::Warden);
    give(&mut b, &[CardId::TractorBeam]);
    assert!(EnemyId::Warden.immovable());
    assert!(EnemyId::Seal.immovable());
    assert!(EnemyId::UnknownContact.immovable());
    assert!(!EnemyId::ScrapKing.immovable());
    assert_eq!(
        b.play_card(0, Target::Enemy(warden)),
        Err(RuleError::TargetInvalid)
    );
}

#[test]
fn seal_bolt_and_replacements() {
    let mut b = battle(
        AdmiralId::Vance,
        &[
            (EnemyId::GuardCruiser, Row::Front, 1),
            (EnemyId::Seal, Row::Back, 1),
        ],
    );
    b.replacements = vec![EnemyId::Raiders.into()];
    unit(&mut b, EnemyId::GuardCruiser).hull = 5;
    let mut events = b
        .run_station(
            Station::Weapons,
            Target::Enemy(uid(&b, EnemyId::GuardCruiser)),
        )
        .unwrap();
    events.extend(b.end_turn());
    assert!(
        events
            .iter()
            .any(|e| matches!(e, BattleEvent::Arrived { .. }))
    );
    assert_eq!(
        unit(&mut b, EnemyId::Raiders).slot,
        EnemySlot::new(Row::Front, 1)
    );
    assert!(b.replacements.is_empty());

    assert_eq!(b.flagship.hull, 42);
    let events = b.end_turn();
    assert!(events.iter().any(|e| matches!(
        e,
        BattleEvent::EnemyAction {
            action: Action::Bolt,
            ..
        }
    )));
    assert!(b.enemies.iter().all(|e| e.shield == 4));
    let seal = uid(&b, EnemyId::Seal);
    unit(&mut b, EnemyId::Seal).hull = 1;
    give(&mut b, &[CardId::OrbitalStrike]);
    play(&mut b, CardId::OrbitalStrike, Target::Enemy(seal));
    assert_eq!(b.result, Some(BattleResult::Won));
    assert_eq!(b.enemies.len(), 1);
}

/// Der Durchbruch: Mit dem Siegel ist das Gefecht nicht gewonnen. Was noch steht, zerreißt es ohne Abschuss,
/// Nachrücker bleiben aus, der Unbekannte Kontakt trifft in der Mitte der Front ein und handelt erst in der nächsten
/// Runde; die Gefechtsuhr zählt von vorn. Erst sein Fall gewinnt, auch wenn seine Brut noch steht.
#[test]
fn breach_after_the_seal() {
    let mut b = battle(
        AdmiralId::Vance,
        &[
            (EnemyId::GuardCruiser, Row::Front, 1),
            (EnemyId::Seal, Row::Back, 1),
        ],
    );
    b.replacements = vec![EnemyId::Raiders.into()];
    b.breach = Some(EnemyId::UnknownContact.into());
    b.round = 9;
    assert_eq!(b.clock(), 2);
    let seal = uid(&b, EnemyId::Seal);
    unit(&mut b, EnemyId::Seal).hull = 1;
    give(&mut b, &[CardId::OrbitalStrike]);
    let events = play(&mut b, CardId::OrbitalStrike, Target::Enemy(seal));
    assert_eq!((b.result, b.kills), (None, 1));
    assert!(b.replacements.is_empty() && b.breach.is_none());
    let breach = events.iter().position(|e| *e == BattleEvent::Breach);
    let breach = breach.expect("Durchbruch");
    assert!(matches!(
        events[breach + 1],
        BattleEvent::Destroyed {
            target: UnitRef::Enemy {
                id: EnemyId::GuardCruiser,
                ..
            },
            cause: DestroyCause::Breach,
        }
    ));
    assert!(matches!(
        events[breach + 2],
        BattleEvent::Arrived {
            unit: UnitRef::Enemy {
                id: EnemyId::UnknownContact,
                ..
            }
        }
    ));
    assert_eq!(b.enemies.len(), 1);
    let contact = &b.enemies[0];
    assert_eq!(
        (contact.id, contact.slot, contact.hull),
        (EnemyId::UnknownContact, EnemySlot::new(Row::Front, 1), 80)
    );
    assert_eq!(b.clock(), 0);

    let hull = b.flagship.hull;
    let events = b.end_turn();
    let acted = |e: &BattleEvent| matches!(e, BattleEvent::EnemyAction { .. });
    assert!(!events.iter().any(acted));
    assert_eq!(b.enemies[0].intents[0], Action::Fire);
    b.end_turn();
    assert_eq!(b.flagship.hull, hull - 10);

    // Mit ihm fällt seine Brut: Sie hält den Sieg nicht auf.
    b.end_turn();
    assert!(b.enemies.iter().any(|e| e.id == EnemyId::Brood));
    let contact = uid(&b, EnemyId::UnknownContact);
    unit(&mut b, EnemyId::UnknownContact).hull = 1;
    b.run_station(Station::Weapons, Target::Enemy(contact))
        .unwrap();
    assert_eq!((b.result, b.kills), (Some(BattleResult::Won), 2));
}

/// Lebende Hülle: Der Unbekannte Kontakt wächst in der Auflösung nach, höchstens bis zur vollen Hülle, und nur, wenn
/// ihn in der Runde kein Schuss und keine Angriffskarte getroffen hat und er nicht brennt.
#[test]
fn unknown_contact_regenerates_when_left_alone() {
    let mut b = battle(AdmiralId::Osei, &[(EnemyId::UnknownContact, Row::Front, 1)]);
    let contact = uid(&b, EnemyId::UnknownContact);
    unit(&mut b, EnemyId::UnknownContact).hull = 70;
    let events = b.end_turn();
    let regenerated = |events: &[BattleEvent]| {
        events.iter().find_map(|e| match e {
            BattleEvent::Regenerated { amount, .. } => Some(*amount),
            _ => None,
        })
    };
    assert_eq!(regenerated(&events), Some(4));
    unit(&mut b, EnemyId::UnknownContact).hull = 78;
    assert_eq!(regenerated(&b.end_turn()), Some(2));
    assert_eq!(b.enemy(contact).unwrap().hull, 80);
    // Ein Treffer hält das Wachstum für diese Runde an: 80 − 7 (Waffen der Bastion), kein Zuwachs.
    assert_eq!(b.enemy(contact).unwrap().regeneration(), 4);
    b.run_station(Station::Weapons, Target::Enemy(contact))
        .unwrap();
    assert_eq!(b.enemy(contact).unwrap().regeneration(), 0);
    assert_eq!(regenerated(&b.end_turn()), None);
    assert_eq!(b.enemy(contact).unwrap().hull, 73);
    unit(&mut b, EnemyId::UnknownContact).hull = 60;
    unit(&mut b, EnemyId::UnknownContact).burning = true;
    assert_eq!(regenerated(&b.end_turn()), None);
    assert_eq!(b.enemy(contact).unwrap().hull, 58);
}

/// Der Unbekannte Kontakt stößt Brut aus: Sie weicht eine Runde aus, rammt in der nächsten und ist weg. Ihn selbst
/// verschiebt kein Traktorstrahl; sein aufgeladener Schlag trifft alle drei Spalten.
#[test]
fn unknown_contact_calls_brood() {
    let mut b = battle(AdmiralId::Osei, &[(EnemyId::UnknownContact, Row::Front, 1)]);
    let contact = uid(&b, EnemyId::UnknownContact);
    give(&mut b, &[CardId::TractorBeam]);
    assert_eq!(
        b.play_card(0, Target::Enemy(contact)),
        Err(RuleError::TargetInvalid)
    );
    b.end_turn();
    b.end_turn();
    let brood = unit(&mut b, EnemyId::Brood).clone();
    assert_eq!(brood.slot, EnemySlot::new(Row::Front, 0));
    assert_eq!(brood.intents, [Action::Evade, Action::Ram]);
    b.end_turn();
    let all = [true; 3];
    assert_eq!(
        b.announced(contact)[0].action,
        Action::ColumnFire { columns: all }
    );
    let events = b.end_turn();
    let spent = |e: &BattleEvent| matches!(e, BattleEvent::FireshipSpent { .. });
    assert!(events.iter().any(spent));
    let damage: Vec<i32> = (hits_on(&events, UnitRef::Flagship).iter())
        .map(|hit| hit.hull)
        .collect();
    assert_eq!(damage, [10, 20]);
    assert_eq!(b.enemies.len(), 1);
}

#[test]
fn deck_cycles_through_discard_and_doctrines_leave() {
    let mut b = battle(AdmiralId::Osei, &[(EnemyId::Spotter, Row::Back, 0)]);
    assert_eq!((b.hand.len(), b.draw_pile.len()), (5, 5));
    b.end_turn();
    assert_eq!(
        (b.hand.len(), b.draw_pile.len(), b.discard_pile.len()),
        (5, 0, 5)
    );
    b.hand[0] = DeckCard::new(CardId::FireControlDoctrine);
    b.play_card(0, Target::None).unwrap();
    let events = b.end_turn();
    assert!(events.contains(&BattleEvent::Shuffled));
    assert_eq!(
        (b.hand.len(), b.draw_pile.len(), b.discard_pile.len()),
        (5, 4, 0)
    );
    assert_eq!(b.doctrines.len(), 1);
    assert_eq!(b.flagship.fire_control, 1);
    // Die Hand zeigt den Zuschlag nur auf Angriffskarten mit fester Zahl.
    assert_eq!(b.card_bonus(CardId::Torpedo), 1);
    assert_eq!(b.card_bonus(CardId::CollisionCourse), 0);
    assert_eq!(b.card_bonus(CardId::EmergencyShields), 0);
}

/// Ablativpanzerung bleibt als Doktrin liegen: Sie kommt nicht mit dem Deck zurück und stapelt sich nicht.
#[test]
fn ablative_armor_is_a_doctrine() {
    let mut b = battle(AdmiralId::Osei, &[(EnemyId::Spotter, Row::Back, 0)]);
    give(&mut b, &[CardId::AblativeArmor]);
    play(&mut b, CardId::AblativeArmor, Target::None);
    assert_eq!(b.flagship_armor(), 1);
    assert_eq!(b.doctrines, [DeckCard::new(CardId::AblativeArmor)]);
    assert!(b.discard_pile.is_empty());
}

#[test]
fn battle_clock_and_spotter() {
    let mut b = battle(
        AdmiralId::Osei,
        &[
            (EnemyId::GuardCruiser, Row::Front, 0),
            (EnemyId::Spotter, Row::Back, 1),
        ],
    );
    let cruiser = uid(&b, EnemyId::GuardCruiser);
    assert_eq!(b.announced(cruiser)[0].damage, 5);
    b.round = 7;
    let events = b.end_turn();
    assert!(events.contains(&BattleEvent::Clock { bonus: 1 }));
    assert_eq!(b.announced(cruiser)[0].damage, 6);
    give(&mut b, &[CardId::RadioSilence]);
    let spotter = uid(&b, EnemyId::Spotter);
    play(&mut b, CardId::RadioSilence, Target::Enemy(spotter));
    assert_eq!(b.announced(cruiser)[0].damage, 5);
}

#[test]
fn won_when_only_spotter_remains() {
    let mut b = battle(
        AdmiralId::Vance,
        &[
            (EnemyId::Raiders, Row::Front, 1),
            (EnemyId::Spotter, Row::Back, 1),
        ],
    );
    unit(&mut b, EnemyId::Raiders).hull = 1;
    let raiders = uid(&b, EnemyId::Raiders);
    b.run_station(Station::Weapons, Target::Enemy(raiders))
        .unwrap();
    assert_eq!(b.result, Some(BattleResult::Won));
    assert_eq!(b.enemies.len(), 1);
}

#[test]
fn radio_silence_zeroes_charged_intent() {
    let mut b = example_round();
    let besieger = uid(&b, EnemyId::Besieger);
    assert_eq!(b.announced(besieger)[0].damage, 16);
    give(&mut b, &[CardId::RadioSilence]);
    play(&mut b, CardId::RadioSilence, Target::Enemy(besieger));
    assert_eq!(b.announced(besieger)[0].damage, 0);
}

#[test]
fn upgrades() {
    let up = |id: CardId| (id.cost(true), id.value(true));
    assert_eq!(up(CardId::Torpedo), (2, 8));
    assert_eq!(up(CardId::HeatSeeker), (2, 7));
    assert_eq!(up(CardId::CoupDeGrace), (2, 5));
    assert_eq!(up(CardId::CollisionCourse), (3, 2));
    assert_eq!(up(CardId::EmergencyShields), (1, 7));
    assert_eq!(up(CardId::BattleStations), (2, 4));
    assert_eq!(up(CardId::Overcharge), (0, 5));
    assert_eq!(up(CardId::MicroJump), (1, 0));
    assert_eq!(up(CardId::FireControlDoctrine), (1, 1));
    assert_eq!(up(CardId::Countermeasures), (0, 0));

    let mut b = battle(AdmiralId::Vance, &[(EnemyId::Spotter, Row::Front, 0)]);
    b.hand = vec![DeckCard {
        id: CardId::Torpedo,
        upgraded: true,
    }];
    let spotter = uid(&b, EnemyId::Spotter);
    let hit = b.preview_card(0, Target::Enemy(spotter)).unwrap()[0].breakdown;
    assert_eq!(hit.base, 8);
}

#[test]
fn collision_course() {
    let mut b = battle(AdmiralId::Vance, &[(EnemyId::GuardCruiser, Row::Front, 0)]);
    give(&mut b, &[CardId::CollisionCourse]);
    let cruiser = uid(&b, EnemyId::GuardCruiser);
    let events = play(&mut b, CardId::CollisionCourse, Target::Enemy(cruiser));
    assert_eq!(hits_on(&events, enemy_ref(cruiser))[0].base, 22);
    assert!(events.iter().any(|e| matches!(
        e,
        BattleEvent::Destroyed {
            cause: DestroyCause::Rammed,
            ..
        }
    )));
    assert_eq!(b.flagship.hull, 46);
}

#[test]
fn raiders_evade_after_hit() {
    let mut b = battle(AdmiralId::Osei, &[(EnemyId::Raiders, Row::Front, 0)]);
    b.enemies[0].hull = 20;
    b.enemies[0].max_hull = 20;
    b.run_station(Station::Weapons, Target::Enemy(uid(&b, EnemyId::Raiders)))
        .unwrap();
    assert!(!b.enemies[0].is_evading());
    b.end_turn();
    // Angesagt heißt aktiv: Die Staffel weicht schon in diesem Spielerzug aus, im nächsten nicht mehr.
    assert_eq!(b.enemies[0].intents[0], Action::Evade);
    assert!(b.enemies[0].is_evading());
    b.end_turn();
    assert!(!b.enemies[0].is_evading());
}

#[test]
fn emergency_generator_and_defeat() {
    let mut b = battle(AdmiralId::Vance, &[(EnemyId::GuardCruiser, Row::Front, 0)]);
    b.emergency_generator_available = true;
    b.flagship.hull = 3;
    b.run_station(Station::Maneuver, Target::Column(0)).unwrap();
    let events = b.end_turn();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, BattleEvent::EmergencyGenerator { .. }))
    );
    assert!(b.emergency_generator_used);
    assert_eq!((b.flagship.hull, b.result), (1, None));
    b.run_station(Station::Maneuver, Target::Column(1)).unwrap();
    let events = b.end_turn();
    assert_eq!(b.result, Some(BattleResult::Lost));
    assert_eq!(
        events.last(),
        Some(&BattleEvent::BattleEnded {
            result: BattleResult::Lost
        })
    );
}

#[test]
fn serde_names() {
    let json = |v: serde_json::Value| v.as_str().unwrap().to_owned();
    assert_eq!(
        json(serde_json::json!(CardId::CoupDeGrace)),
        "coup_de_grace"
    );
    assert_eq!(
        json(serde_json::json!(EnemyId::TorpedoWing)),
        "torpedo_wing"
    );
    let module = voidfleet_core::modules::ModuleId::FireControlComputer;
    assert_eq!(json(serde_json::json!(module)), "fire_control_computer");
}

/// Dev-Konsole: Reparatur ohne Reparaturgrenze bis höchstens zur vollen Hülle; Zerstören wie ein Abschuss, leerer
/// Slot ergibt `None`, die letzte Einheit gewinnt das Gefecht.
#[test]
fn dev_repair_and_destroy() {
    let mut b = battle(
        AdmiralId::Osei,
        &[
            (EnemyId::Spotter, Row::Front, 0),
            (EnemyId::GuardCruiser, Row::Back, 2),
        ],
    );
    b.flagship.hull = 1;
    b.flagship.repaired = voidfleet_core::data::rules().battle.repair_limit;
    b.dev_repair(5);
    assert_eq!(b.flagship.hull, 6);
    b.dev_repair(10_000);
    assert_eq!(b.flagship.hull, b.flagship.max_hull);

    assert!(b.dev_destroy(EnemySlot::new(Row::Front, 1)).is_none());
    let events = b.dev_destroy(EnemySlot::new(Row::Back, 2)).unwrap();
    assert!(matches!(
        events[0],
        BattleEvent::Destroyed {
            cause: DestroyCause::Shot,
            ..
        }
    ));
    assert_eq!(b.result, Some(BattleResult::Won));
}

/// Dev-Konsole: Schaden ohne Abzüge, `/god` hält die Hülle bei 1; Brand, Schild und Gegner setzen; Ende sofort.
#[test]
fn dev_state_commands() {
    let mut b = battle(AdmiralId::Osei, &[(EnemyId::GuardCruiser, Row::Front, 1)]);
    b.dev_immortal = true;
    b.dev_damage(10_000);
    assert_eq!((b.flagship.hull, b.result), (1, None));
    b.dev_immortal = false;
    b.dev_damage(1);
    assert_eq!(b.result, Some(BattleResult::Lost));

    let mut b = battle(AdmiralId::Osei, &[(EnemyId::GuardCruiser, Row::Front, 1)]);
    let front = EnemySlot::new(Row::Front, 1);
    assert!(b.dev_spawn(EnemyId::Raiders, front).is_none());
    let back = EnemySlot::new(Row::Back, 0);
    b.dev_spawn(EnemyId::Raiders, back).unwrap();
    assert_eq!(b.enemies.len(), 2);
    b.dev_burn(Some(back)).unwrap();
    b.dev_burn(None).unwrap();
    assert!(b.flagship.burning && b.enemies[1].burning);
    b.dev_shield(4, Some(front)).unwrap();
    assert_eq!(b.enemies[0].shield, 4);
    assert!(
        b.dev_shield(4, Some(EnemySlot::new(Row::Back, 2)))
            .is_none()
    );
    b.dev_end(BattleResult::Won);
    assert_eq!(b.result, Some(BattleResult::Won));
}
