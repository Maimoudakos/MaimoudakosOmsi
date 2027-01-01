use super::*;
use crate::game::tests::walker_remote;

const WHEEL: VarId = 0;
const LAMP: VarId = 1;

/// Another player's bus with a wheel that turns and a lamp.
fn bus() -> RemoteVehicle {
    let mut rv = walker_remote(&mut Default::default(), &Default::default());
    rv.vehicle.state.vars = vec![0.0; 2];
    let ids: hashbrown::HashSet<VarId> = [WHEEL].into_iter().collect();
    Arc::get_mut(&mut rv.table).expect("its own").animations = ids.clone();
    rv.animations = animation_sync::Animations::new(ids);
    rv.vars = Some(VarTable {
        hash: 5,
        floats: vec![WHEEL, LAMP],
        strings: Vec::new(),
    });
    rv
}

fn parts(sent_ms: u32, whole: bool, values: &[(u16, f32)]) -> Parts {
    Parts {
        from: 2,
        sent_ms,
        table: 5,
        whole,
        values: values.to_vec(),
    }
}

/// How long ago (s) the wheel stood as it is drawn now. It turns by one a second; the bus has
/// come sixty times a second for one second, all its parts ten times, and what moved with the
/// bus as well (`driven`).
fn wheel_is_late(driven: bool) -> f64 {
    let mut rv = bus();
    let now = Instant::now();
    let mut states = std::collections::VecDeque::new();
    for k in 0..=60u32 {
        let ms = 1000 + k * 1000 / 60;
        let pose = Pose {
            sent_ms: ms,
            ..Default::default()
        };
        states.push_back((now - Duration::from_millis((2000 - ms) as u64), pose));
    }
    rv.take_samples(&states);
    for (_, p) in &states {
        let value = p.sent_ms as f32 / 1000.0;
        if driven {
            rv.take_parts(parts(p.sent_ms, true, &[(0, value)]));
        } else if p.sent_ms % 100 == 0 {
            rv.animations.push(WHEEL, p.sent_ms, value);
        }
    }
    rv.interpolated(crate::remote::lan_now())
        .expect("states to draw");
    2.0 - rv.animations.value(WHEEL, rv.animation_time).unwrap() as f64
}

#[test]
fn the_wheel_we_turn_is_drawn_with_the_bus_and_not_a_fifth_of_a_second_behind() {
    let (others, ours) = (wheel_is_late(false), wheel_is_late(true));
    assert!(others > 0.2, "{others}");
    assert!((0.0..0.06).contains(&ours), "{ours}");
}

#[test]
fn a_part_that_begins_to_move_stood_still_until_then() {
    let mut rv = bus();
    rv.take_parts(parts(1000, true, &[(0, 0.0)]));
    for ms in [1016, 1033, 1050] {
        rv.take_parts(parts(ms, true, &[]));
    }
    rv.take_parts(parts(1066, true, &[(0, 1.0)]));
    assert_eq!(rv.animations.value(WHEEL, Some(1.05)), Some(0.0));
    let half = rv.animations.value(WHEEL, Some(1.058)).unwrap();
    assert!((half - 0.5).abs() < 0.01, "{half}");
    // (not all that moved was in it: nothing is known of the wheel's rest)
    rv.take_parts(parts(1083, false, &[]));
    rv.take_parts(parts(1100, true, &[(0, 2.0)]));
    let on = rv.animations.value(WHEEL, Some(1.083)).unwrap();
    assert!((on - 1.5).abs() < 0.01, "{on}");
}

#[test]
fn late_and_foreign_parts_change_nothing_and_without_news_the_slower_samples_do() {
    let mut rv = bus();
    rv.take_parts(parts(1000, true, &[(0, 1.0), (1, 1.0), (9, 1.0)]));
    rv.take_parts(parts(990, true, &[(0, 7.0), (1, 7.0)]));
    let other = Parts {
        table: 6,
        ..parts(1100, true, &[(1, 7.0)])
    };
    rv.take_parts(other);
    rv.take_parts(parts(1100, true, &[(0, f32::NAN)]));
    assert_eq!(rv.synced.get(&LAMP), Some(&1.0));
    assert_eq!(rv.animations.value(WHEEL, Some(2.0)), Some(1.0));
    assert!(rv.parts.fresh());
    rv.interpolated(crate::remote::lan_now());
    assert_eq!(rv.track.min_delay, 0.0);
    rv.parts.at = Instant::now().checked_sub(LAPSE);
    rv.interpolated(crate::remote::lan_now());
    assert!(rv.track.min_delay > 0.2);
    // their game began anew: its clock starts over
    rv.take_parts(parts(60_000, true, &[]));
    rv.take_parts(parts(20, true, &[(1, 3.0)]));
    assert_eq!(rv.synced.get(&LAMP), Some(&3.0));
}

#[test]
fn what_is_seen_of_a_bus_is_told_and_not_its_inner_workings() {
    let mut game = LanGame::default();
    let made = walker_remote(&mut Default::default(), &Default::default());
    let mut table = Arc::into_inner(made.table).expect("its own");
    table.animations = [7].into_iter().collect();
    table.lamps = vec![("lamp".into(), 9)];
    let vars = VarTable {
        hash: 5,
        floats: vec![6, 7, 8, 9],
        strings: Vec::new(),
    };
    assert_eq!(seen(&mut game, 1, &vars, &table), [1, 3]);
}

#[test]
fn what_is_shown_is_the_bus_our_player_drives() {
    use crate::control::Word;
    use crate::shared_wheel::{Driven, SharedWheel};
    let own = bus().vehicle;
    let mut game = LanGame::default();
    let mut theirs = bus();
    theirs.last = Pose {
        speed_kmh: 43.0,
        passengers: 7,
        line: " 100 ".into(),
        destination: "Zoo".into(),
        ..Default::default()
    };
    game.remotes.insert(3, theirs);
    let mut w = SharedWheel::default();
    let shown = |w: &SharedWheel| {
        let d: Driven = w.driven(&game, Some(&own)).unwrap();
        (d.speed, d.riding(Some(2)), d.signs(), d.theirs.is_some())
    };
    let ours = (0.0, Some(2), None, false);
    assert_eq!(shown(&w), ours);
    // being offered their bus, one still drives the own one
    w.hear(None, 3, Word::Offer, 9);
    assert_eq!(shown(&w), ours);
    w.answer(None, true);
    w.hear(None, 3, Word::Go, 9);
    let signs = Some(("100".to_string(), "Zoo".to_string()));
    assert_eq!(shown(&w), (43.0, Some(7), signs, true));
    w.hear(None, 3, Word::End, 9);
    assert_eq!(shown(&w), ours);
}

/// A link that stalled brings a slow sample and the parts of the time before it at once.
#[test]
fn what_comes_at_once_after_a_stall_keeps_the_wheels_whole_way() {
    let mut game = LanGame::default();
    game.remotes.insert(2, bus());
    // (left and right again, and in the middle when the slow sample was taken)
    let way = [0.0, 0.4, 0.8, 0.4, 0.0f32];
    let sent = |k: usize| 1000 + 16 * k as u32;
    let feed = (way.iter().enumerate()).map(|(k, v)| parts(sent(k), true, &[(0, *v)]));
    let slow = omsi_net::vars::VarsIn {
        id: 2,
        table: 5,
        sent_ms: sent(4),
        floats: vec![(0, 0.0)],
        ..Default::default()
    };
    take_values(&mut game, feed.collect(), vec![slow]);
    for (k, v) in way.iter().enumerate() {
        let at = game.remotes[&2]
            .animations
            .value(WHEEL, Some(sent(k) as f64 / 1000.0));
        assert_eq!(at, Some(*v), "{k}");
    }
}
