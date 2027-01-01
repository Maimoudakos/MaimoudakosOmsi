use super::*;

fn away() -> Wheel {
    let mut w = Wheel::default();
    w.drive_other(0.0, 0.1);
    w
}

fn sent(w: &mut Wheel) -> Vec<(String, bool)> {
    w.take_sent().1
}

#[test]
fn what_the_mouse_does_reads_back_as_it_was_said() {
    for hand in [
        Hand::Hold(None, "cp_tuer 1"),
        Hand::Hold(Some(1), "rear_flap"),
        Hand::Drag(-12.5, 3.0),
        Hand::Notch(-40.0, "ignition"),
        Hand::Keep,
    ] {
        assert_eq!(Hand::parse(&hand.name()), Some(hand));
    }
    for bad in [
        "horn", "@", "@service", "@m", "@mx a", "@dnan 1", "@dinf 0", "@é a",
    ] {
        assert_eq!(Hand::parse(bad), None, "{bad}");
    }
    assert_eq!(Hand::parse("@d1e9 0"), Some(Hand::Drag(DRAG_FAR, 0.0)));
}

#[test]
fn a_dragged_switch_loses_no_movement_and_floods_nothing() {
    let mut w = away();
    assert!(w.grab(None, "knob"));
    // a second of dragging at 240 frames a second
    for _ in 0..240 {
        assert!(w.drag(1.0, 0.0));
        w.pedals(1.0 / 240.0, Axes::default());
    }
    w.drag(5.0, 0.0);
    w.let_go(false);
    let out = sent(&mut w);
    assert_eq!(out.first(), Some(&("@m0 knob".to_string(), true)));
    assert_eq!(out.last(), Some(&("@m0 knob".to_string(), false)));
    assert!(out.len() <= 34, "{} messages", out.len());
    let moved: f32 = (out.iter())
        .filter_map(|(n, _)| match Hand::parse(n) {
            Some(Hand::Drag(x, _)) => Some(x),
            _ => None,
        })
        .sum();
    assert_eq!(moved, 245.0);
    // held still, nothing is said
    w.grab(None, "knob");
    sent(&mut w);
    for _ in 0..60 {
        w.pedals(1.0 / 60.0, Axes::default());
    }
    assert!(sent(&mut w).is_empty());
}

#[test]
fn one_switch_at_a_time_is_held_and_one_that_cannot_be_named_is_left_alone() {
    let mut w = away();
    w.grab(None, "a");
    w.grab(Some(0), "b");
    let names: Vec<_> = sent(&mut w);
    let want = [("@m0 a", true), ("@m0 a", false), ("@m1 b", true)];
    assert_eq!(names, want.map(|(n, d)| (n.to_string(), d)));
    w.let_go(true);
    assert_eq!(sent(&mut w), [("@k".to_string(), false)]);
    w.let_go(false);
    assert!(!w.grab(None, &"x".repeat(MAX_NAME)));
    w.notch(1.0, &"x".repeat(MAX_NAME));
    assert!(sent(&mut w).is_empty());
    // at the own wheel the mouse is the own bus's
    let mut own = Wheel::default();
    assert!(!own.drag(1.0, 1.0) && !own.grab(None, "a"));
}

/// One of two games in a session: what the game does with what it hears.
struct Game {
    lan: LanSession,
    wheel: SharedWheel,
    aboard: Option<u32>,
    news: Vec<(News, bool)>,
    /// The switches our player works next, and what the driver of our bus worked.
    works: Vec<(String, bool)>,
    worked: Vec<String>,
    /// The game is gone without a word.
    crashed: bool,
}

impl Game {
    fn new(lan: LanSession) -> Game {
        Game {
            lan,
            wheel: SharedWheel::default(),
            aboard: None,
            news: Vec::new(),
            works: Vec::new(),
            worked: Vec::new(),
            crashed: false,
        }
    }

    fn told(&mut self, (ours, theirs): Both) {
        for (news, own) in [(ours, true), (theirs, false)] {
            let Some(news) = news else { continue };
            if matches!(news, News::Asked(id) if self.wheel.asking.of() == Some(id)) {
                self.wheel.asking.stop();
                self.wheel.answer(Some(&mut self.lan), true);
                continue;
            }
            self.news.push((news, own));
        }
    }

    fn tick(&mut self, dt: f32, axes: Axes) {
        self.lan.tick(dt, &omsi_net::Pose::default());
        for (from, text) in self.lan.take_commands() {
            if let Some((word, n)) = crate::control::parse(&text) {
                let news = self.wheel.hear(Some(&mut self.lan), from, word, n);
                self.told(news);
            }
        }
        let frame = Frame {
            bus: Some(1),
            aboard: self.aboard,
            paused: false,
        };
        let works = std::mem::take(&mut self.works);
        let news = (self.wheel).step(&mut self.lan, dt, &frame, (axes, works));
        self.told(news);
        let events = self.wheel.lending.take_events();
        self.worked.extend(events.into_iter().map(|e| e.name));
    }

    fn lines(&self, id: u32, aboard: bool, theirs: bool) -> Vec<&'static str> {
        let lines = self.wheel.lines(id, aboard, theirs);
        lines.into_iter().map(|l| l.1).collect()
    }
}

fn pedal(k: usize) -> f32 {
    0.25 * (k + 1) as f32
}

fn run(games: &mut [Game], until: impl Fn(&[Game]) -> bool) {
    for _ in 0..600 {
        if until(games) {
            return;
        }
        for (k, g) in games.iter_mut().enumerate().filter(|g| !g.1.crashed) {
            let throttle = pedal(k);
            g.tick(
                0.05,
                Axes {
                    throttle,
                    ..Default::default()
                },
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let news: Vec<_> = games.iter().map(|g| &g.news).collect();
    panic!("never: {news:?}");
}

/// Two games joined, the asking one (`asker`, 0 the host) in the other's bus.
fn session(asker: usize) -> ([Game; 2], [u32; 2]) {
    let world = omsi_net::WorldInfo::default();
    let host = LanSession::host(0, "host", world.clone(), false).unwrap();
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], host.local_addr().unwrap().port()));
    let client = LanSession::join_addr(vec![addr], None, "client", world).unwrap();
    let mut games = [Game::new(host), Game::new(client)];
    run(&mut games, |g| {
        g[1].lan.my_id != 0 && g[0].lan.peers().next().is_some()
    });
    let ids = [games[0].lan.my_id, games[1].lan.my_id];
    games[asker].aboard = Some(ids[1 - asker]);
    (games, ids)
}

#[test]
fn either_player_asks_for_the_others_bus_drives_it_and_gives_it_back() {
    for asker in [0, 1] {
        let owner = 1 - asker;
        let (mut g, ids) = session(asker);
        assert_eq!(g[asker].lines(ids[owner], false, true), ["ask"]);
        g[asker].wheel.ask(ids[owner]);
        run(&mut g, |g| {
            g[owner].news == [(News::Wanted(ids[asker]), true)]
        });
        // nobody drives before the owner says so
        assert_eq!(g[owner].wheel.lending.peer(), None);
        assert_eq!(g[owner].lines(ids[asker], true, false), ["lend", "deny"]);
        assert_eq!(g[asker].lines(ids[owner], false, true), ["unask"]);
        g[owner].news.clear();
        let Game { lan, wheel, .. } = &mut g[owner];
        wheel.offer(Some(lan), ids[asker], Some(1));
        let pedal = pedal(asker);
        run(&mut g, |g| {
            (g[owner].wheel.lending.axes()).is_some_and(|a| (a.throttle - pedal).abs() < 0.01)
        });
        assert_eq!(g[owner].news, [(News::Lent(ids[asker]), true)]);
        assert_eq!(g[asker].news, [(News::Driving(ids[owner]), false)]);
        // the roles are each player's own, and nobody is still asked for anything
        assert_eq!(g[owner].wheel.lending.driver(), Some(ids[asker]));
        assert_eq!(g[asker].wheel.borrowing.owner(), Some(ids[owner]));
        assert_eq!(g[asker].wheel.lending.driver(), None);
        assert_eq!(g[owner].wheel.borrowing.owner(), None);
        assert_eq!(g[owner].lines(ids[asker], true, false), ["back"]);
        assert_eq!(g[asker].lines(ids[owner], false, true), ["leave"]);
        let left = g[asker].wheel.borrowing.end();
        g[asker].told((None, left));
        run(&mut g, |g| g[owner].wheel.lending.peer().is_none());
        assert_eq!(g[owner].news.last(), Some(&(News::Ended(ids[asker]), true)));
        assert_eq!(g[asker].lines(ids[owner], false, true), ["ask"]);
        // and once more, which the numbers of the first time do not stop
        g[asker].wheel.ask(ids[owner]);
        run(&mut g, |g| g[owner].wheel.asking.wanted_by(ids[asker]));
    }
}

#[test]
fn a_request_is_rejected_and_the_buses_stay_their_owners() {
    for asker in [0, 1] {
        let owner = 1 - asker;
        let (mut g, ids) = session(asker);
        g[asker].wheel.ask(ids[owner]);
        run(&mut g, |g| g[owner].wheel.asking.wanted_by(ids[asker]));
        let Game { lan, wheel, .. } = &mut g[owner];
        wheel.deny(Some(lan), ids[asker]);
        run(&mut g, |g| {
            g[asker].news == [(News::Denied(ids[owner]), false)]
        });
        assert_eq!(g[asker].lines(ids[owner], false, true), ["ask"]);
        assert_eq!(g[owner].lines(ids[asker], true, false), ["lend"]);
        assert_eq!(g[owner].wheel.lending.peer(), None);
        assert_eq!(g[asker].wheel.borrowing.owner(), None);
    }
}

/// A host and two players in one session, and their numbers.
fn three() -> ([Game; 3], [u32; 3]) {
    let world = omsi_net::WorldInfo::default();
    let ([host, client], _) = session(0);
    let port = host.lan.local_addr().unwrap().port();
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let third = LanSession::join_addr(vec![addr], None, "third", world).unwrap();
    let mut games = [host, client, Game::new(third)];
    run(&mut games, |g| {
        g[2].lan.my_id != 0 && g[0].lan.peers().count() == 2 && g[1].lan.peers().count() == 2
    });
    let ids = [0, 1, 2].map(|k| games[k].lan.my_id);
    (games, ids)
}

/// Player `driver` asks for the bus of `owner`, who lends it.
fn lend(g: &mut [Game], ids: &[u32], owner: usize, driver: usize) {
    g[driver].aboard = Some(ids[owner]);
    g[driver].wheel.ask(ids[owner]);
    run(g, |g| g[owner].wheel.asking.wanted_by(ids[driver]));
    let Game { lan, wheel, .. } = &mut g[owner];
    wheel.offer(Some(lan), ids[driver], Some(1));
    run(g, |g| drives(g, ids, owner, driver));
}

/// The pedals of `driver`, and no others, work the bus of `owner`, and both games know it.
fn drives(g: &[Game], ids: &[u32], owner: usize, driver: usize) -> bool {
    let axes = g[owner].wheel.lending.axes();
    axes.is_some_and(|a| (a.throttle - pedal(driver)).abs() < 0.01)
        && g[owner].wheel.lending.driver() == Some(ids[driver])
        && g[driver].wheel.borrowing.owner() == Some(ids[owner])
}

#[test]
fn two_players_drive_each_others_buses_at_once_and_each_ride_ends_by_itself() {
    // the host with a player, and two players over the host; whichever began
    for [a, b] in [[0, 1], [1, 0], [1, 2]] {
        let (mut g, ids) = three();
        lend(&mut g, &ids, b, a);
        // who drives another's bus is asked for the own one as ever, and may say no
        g[b].aboard = Some(ids[a]);
        g[a].news.clear();
        g[b].wheel.ask(ids[a]);
        run(&mut g, |g| g[a].news == [(News::Wanted(ids[b]), true)]);
        assert_eq!(g[a].lines(ids[b], true, true), ["lend", "deny", "leave"]);
        let Game { lan, wheel, .. } = &mut g[a];
        wheel.deny(Some(lan), ids[b]);
        run(&mut g, |g| {
            g[b].news.last() == Some(&(News::Denied(ids[a]), false))
        });
        assert!(drives(&g, &ids, b, a) && g[a].wheel.lending.peer().is_none());
        // or yes: both drive
        lend(&mut g, &ids, a, b);
        assert!(drives(&g, &ids, b, a) && drives(&g, &ids, a, b));
        for (me, other) in [(a, b), (b, a)] {
            assert_eq!(g[me].lines(ids[other], true, true), ["back", "leave"]);
        }
        // each works the switches of the other's bus
        for k in [a, b] {
            g[k].works = vec![(format!("by_{k}"), true)];
        }
        run(&mut g, |g| {
            g[a].worked == [format!("by_{b}")] && g[b].worked == [format!("by_{a}")]
        });
        // the first gets up: only that ride ends, and the switch it held goes up
        g[a].news.clear();
        g[b].news.clear();
        let left = g[a].wheel.borrowing.end();
        g[a].told((None, left));
        run(&mut g, |g| g[b].wheel.lending.peer().is_none());
        let steps = std::cell::Cell::new(0);
        run(&mut g, |g| {
            assert!(drives(g, &ids, a, b));
            steps.set(steps.get() + 1);
            steps.get() == 100
        });
        assert_eq!(g[a].news, [(News::Ended(ids[b]), false)]);
        assert_eq!(g[b].news, [(News::Ended(ids[a]), true)]);
        assert_eq!(g[b].worked, [format!("by_{a}"), format!("by_{a}")]);
        // it begins again beside the other, whose owner then takes their bus back
        lend(&mut g, &ids, b, a);
        assert!(drives(&g, &ids, a, b));
        let back = g[a].wheel.lending.end();
        g[a].told((back, None));
        assert!(g[a].wheel.lending.axes().is_none());
        run(&mut g, |g| g[b].wheel.borrowing.owner().is_none());
        assert!(drives(&g, &ids, b, a));
    }
}

#[test]
fn a_player_who_is_gone_ends_only_their_own_rides() {
    let (mut g, ids) = three();
    // (the second drives the host's bus, the third that of the second)
    lend(&mut g, &ids, 0, 1);
    lend(&mut g, &ids, 1, 2);
    assert!(drives(&g, &ids, 0, 1));
    g[2].crashed = true;
    run(&mut g, |g| g[1].news.contains(&(News::Lost(ids[2]), true)));
    let axes = g[1].wheel.lending.axes().unwrap();
    assert_eq!(axes.throttle, 0.0, "nobody has a foot on it");
    assert!(drives(&g, &ids, 0, 1));
    run(&mut g, |g| g[1].wheel.lending.peer().is_none());
    assert!(drives(&g, &ids, 0, 1));
    assert!(!g[0].news.iter().any(|n| matches!(n.0, News::Lost(_))));
}

#[test]
fn both_rides_at_once_are_within_what_the_host_takes_from_a_player() {
    let (mut g, ids) = three();
    lend(&mut g, &ids, 1, 2);
    lend(&mut g, &ids, 2, 1);
    let dropped = |g: &[Game]| g[0].lan.peers().map(|p| p.dropped).sum::<u32>();
    // (the waiting above ran faster than the clock)
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let before = dropped(&g);
    let (start, dt) = (std::time::Instant::now(), 1.0 / 60.0f32);
    for frame in 0..150u32 {
        for (k, g) in g.iter_mut().enumerate() {
            let axes = Axes {
                throttle: pedal(k),
                ..Default::default()
            };
            g.lan.send_parts(7, &[(1, frame as f32)], dt);
            g.tick(dt, axes);
        }
        let due = std::time::Duration::from_secs_f32(dt * (frame + 1) as f32);
        std::thread::sleep(due.saturating_sub(start.elapsed()));
    }
    assert_eq!(dropped(&g), before);
    assert!(drives(&g, &ids, 1, 2) && drives(&g, &ids, 2, 1));
}

#[test]
fn an_owner_whose_bus_is_lent_already_is_not_asked() {
    let (mut g, ids) = session(1);
    // (somebody else, not in this session, has the wheel)
    g[0].wheel.offer(None, 77, Some(1));
    g[1].wheel.ask(ids[0]);
    run(&mut g, |g| !g[1].news.is_empty());
    assert_eq!(g[1].news, [(News::Denied(ids[0]), false)]);
    assert!(g[0].news.is_empty() && !g[0].wheel.asking.wanted_by(ids[1]));
}

#[test]
fn a_request_ends_with_the_ride_and_with_the_session() {
    let (mut g, ids) = session(1);
    g[1].wheel.ask(ids[0]);
    run(&mut g, |g| g[0].wheel.asking.wanted_by(ids[1]));
    // out of the bus: nothing is asked any more, and the owner's list forgets it
    g[1].aboard = None;
    run(&mut g, |g| g[1].wheel.asking.of().is_none());
    run(&mut g, |g| !g[0].wheel.asking.wanted_by(ids[1]));
    g[1].aboard = Some(ids[0]);
    g[1].wheel.ask(ids[0]);
    assert_eq!(g[1].wheel.over(), (None, None));
    assert_eq!(g[1].wheel.asking.of(), None);
}

#[test]
fn nothing_the_owner_presses_works_a_bus_another_drives() {
    let mut w = Wheel::default();
    assert!(!w.sent("horn", true), "their own bus, their own horn");
    w.set_afar(Some(Axes {
        brake: 0.1,
        ..Default::default()
    }));
    let own = Axes {
        throttle: 1.0,
        brake: 1.0,
        clutch: 1.0,
        steering: 1.0,
    };
    assert_eq!(w.pedals(0.016, own), (0.0, 0.1));
    assert_eq!(w.rest(own.clutch, own.steering), (0.0, 0.0));
    // one held from before is let go, one pressed now does nothing, let go neither
    assert!(!w.sent("horn", false));
    assert!(w.sent("wiper", true) && w.sent("wiper", false));
    assert!(w.sent_tap(GEAR_UP));
    // the driver's game works it
    w.let_in(true);
    assert!(!w.sent("horn", true) && !w.shut());
    w.let_in(false);
    // held over the end: it does nothing, and the next press is the owner's
    assert!(w.sent("wiper", true));
    w.set_afar(None);
    assert!(w.sent("wiper", false) && !w.sent("wiper", true));
}

#[test]
fn the_cameras_there_go_round_and_begin_at_the_standard_one() {
    let mut w = Wheel::default();
    assert_eq!((w.camera(), w.next_camera(false, 3)), (None, None));
    w.drive_other(0.0, 0.1);
    assert_eq!(w.camera(), Some(0));
    let round = [false, false, false, true, true].map(|back| w.next_camera(back, 3));
    assert_eq!(round, [1, 2, 0, 2, 1].map(Some));
    w.first_camera();
    assert_eq!(w.camera(), Some(0));
    assert_eq!(w.next_camera(true, 1), None, "there is no other");
    w.next_camera(true, 3);
    w.drive_own();
    w.drive_other(0.0, 0.1);
    assert_eq!(w.camera(), Some(0));
}

#[test]
fn the_two_buses_of_a_player_have_their_own_drivers() {
    let mut w = Wheel::default();
    w.drive_other(20.0, 0.1);
    let mine = Axes {
        throttle: 0.7,
        brake: 0.1,
        clutch: 0.2,
        steering: -0.5,
    };
    let theirs = Axes {
        throttle: 0.3,
        brake: 0.0,
        clutch: 0.4,
        steering: 0.9,
    };
    // the own bus stands braked until its driver comes
    assert_eq!(w.pedals(0.016, mine), (0.0, 1.0));
    assert!(w.left_alone());
    w.set_afar(Some(theirs));
    assert!(w.away() && !w.left_alone());
    assert_eq!(w.pedals(0.016, mine), (0.3, 0.0));
    assert_eq!(w.rest(0.0, 0.0), (0.4, 0.9));
    // what this player works goes there, what the driver works is done here
    assert!(w.sent("horn", true) && w.grab(None, "knob"));
    let was = w.let_in(true);
    assert!(!w.away() && !w.sent("horn", true) && !w.sent_tap(GEAR_UP));
    assert!(!w.grab(None, "other") && !w.drag(5.0, 0.0));
    w.notch(1.0, "other");
    w.let_go(false);
    w.let_in(was);
    let (axes, out) = w.take_sent();
    assert_eq!(axes, mine);
    let names: Vec<_> = out.iter().map(|o| (o.0.as_str(), o.1)).collect();
    assert_eq!(names, [("horn", true), ("@m0 knob", true)]);
    // their driver gets up: braked from where the pedal was, and the other ride goes on
    w.set_afar(None);
    let first = w.pedals(0.15, mine);
    assert!(
        first.0 == 0.0 && (0.05..0.2).contains(&first.1),
        "{first:?}"
    );
    for _ in 0..20 {
        w.pedals(0.15, mine);
    }
    assert_eq!(w.pedals(0.15, mine), (0.0, 1.0));
    assert_eq!(w.take_sent().0, mine);
    // and this player gets up while the own bus is driven: it is not braked under its driver
    w.set_afar(Some(theirs));
    w.drive_own();
    assert_eq!(w.pedals(0.016, mine), (0.3, 0.0));
}
