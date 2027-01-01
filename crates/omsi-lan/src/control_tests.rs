use super::*;
use omsi_net::control::Drive;

const DT: f32 = 1.0 / 60.0;

/// The owner's and the driver's side with a way between them that can be cut.
#[derive(Default)]
struct Two {
    own: Lending,
    drv: Borrowing,
    cut: bool,
    /// The driver's player: says yes, and has the pedals here.
    pedals: Axes,
    news: Vec<News>,
    worked: Vec<Event>,
}

const OWNER: u32 = 1;
const DRIVER: u32 = 2;

impl Two {
    fn run(&mut self, seconds: f32) {
        for _ in 0..(seconds / DT).round() as u32 {
            let told = self.own.step(DT);
            self.news.extend(told.news);
            let mut lines = told.say;
            if let Some((_, n, r)) = self.own.answer().filter(|_| !self.cut) {
                self.drv.reply(&ControlIn {
                    from: OWNER,
                    epoch: n,
                    body: Body::Reply(r),
                });
            }
            let (told, input) = self.drv.step(DT, self.pedals);
            if let Some((_, n, i)) = input {
                i.seq += 1;
                let mut d = Vec::new();
                omsi_net::control::encode_drive(&mut d, DRIVER, OWNER, n, i);
                if !self.cut {
                    let c = omsi_net::control::decode(&d, omsi_net::PROTOCOL as u8);
                    self.own.input(c.unwrap().0);
                }
            }
            self.news.extend(told.news);
            lines.extend(told.say);
            for (to, text) in lines.into_iter().filter(|_| !self.cut) {
                let (word, n) = parse(&text).unwrap();
                self.news.extend(match to {
                    OWNER => self.own.hear(DRIVER, word, n),
                    _ => self.drv.hear(OWNER, word, n),
                });
            }
            self.worked.extend(self.own.take_events());
        }
    }

    fn driving() -> Two {
        let mut t = Two::default();
        assert!(t.own.offer(DRIVER) && !t.own.offer(3));
        t.run(0.2);
        assert_eq!(t.news, [News::Asked(OWNER)]);
        assert!(t.own.axes().is_none() && t.own.driver().is_none());
        t.drv.answer(true);
        t.run(0.2);
        assert_eq!(t.news[1..], [News::Lent(DRIVER), News::Driving(OWNER)]);
        assert!(t.drv.driving() && t.own.driver() == Some(DRIVER));
        t.news.clear();
        t
    }
}

#[test]
fn the_drivers_pedals_and_switches_reach_the_bus_and_the_owner_takes_it_back_at_once() {
    let mut t = Two::driving();
    t.pedals.throttle = 0.8;
    assert!(t.drv.press("a", true) && t.drv.press("a", false) && t.drv.press("horn", true));
    t.run(0.1);
    assert!((t.own.axes().unwrap().throttle - 0.8).abs() < 1.0e-3);
    let worked: Vec<_> = t.worked.drain(..).map(|e| (e.name, e.down)).collect();
    let as_done = [("a", true), ("a", false), ("horn", true)].map(|(n, d)| (n.to_string(), d));
    assert_eq!(worked, as_done);
    // with no connection at all, the horn let go and our own pedals back in the same step
    t.cut = true;
    assert_eq!(t.own.end(), Some(News::Ended(DRIVER)));
    assert!(t.own.axes().is_none() && t.own.driver().is_none());
    let horn = Event {
        down: false,
        name: "horn".into(),
    };
    assert_eq!(t.own.take_events(), [horn]);
    // the driver's game hears of it once there is a connection again
    t.cut = false;
    t.run(1.0);
    assert_eq!(t.news, [News::Ended(OWNER)]);
    assert!(!t.drv.driving() && t.own.axes().is_none());
    // and it can be lent again
    assert!(t.own.offer(DRIVER));
    t.news.clear();
    t.run(0.1);
    assert_eq!(t.news, [News::Asked(OWNER)]);
}

#[test]
fn a_link_that_fails_lets_go_of_the_throttle_then_brakes_and_goes_on_with_the_pedals_let_go() {
    let mut t = Two::driving();
    t.pedals.throttle = 1.0;
    t.pedals.steering = 0.3;
    t.drv.press("horn", true);
    t.run(0.1);
    t.worked.clear();
    t.cut = true;
    t.run(0.2);
    assert_eq!(t.own.axes().unwrap().throttle, 1.0, "a moment's gap");
    t.run(0.1);
    let a = t.own.axes().unwrap();
    assert!(a.throttle == 0.0 && a.brake == 0.0 && a.steering > 0.29);
    t.run(0.8);
    assert_eq!(t.worked.len(), 1, "the horn is let go");
    assert!(t.news.contains(&News::Lost(DRIVER)) && t.news.contains(&News::Lost(OWNER)));
    let before = t.own.axes().unwrap().brake;
    assert!(before > 0.0 && before < 0.5, "not all at once: {before}");
    t.run(2.0);
    assert_eq!(t.own.axes().unwrap().brake, 1.0);
    // back, but with the foot still down: the bus stays braked
    (t.cut, t.news) = (false, Vec::new());
    t.run(2.0);
    assert!(t.own.axes().unwrap().brake == 1.0 && t.news.is_empty());
    t.pedals.throttle = 0.0;
    t.run(0.6);
    assert_eq!(t.news, [News::Lent(DRIVER), News::Driving(OWNER)]);
    t.pedals.throttle = 0.5;
    t.run(0.1);
    let a = t.own.axes().unwrap();
    assert!(a.throttle > 0.49 && a.brake == 0.0);
}

#[test]
fn a_driver_who_stays_away_loses_the_bus_and_what_comes_late_moves_nothing() {
    let mut t = Two::driving();
    let n = t.own.answer().unwrap().1;
    t.cut = true;
    t.run(17.0);
    assert!(t.news.contains(&News::Ended(DRIVER)) && t.news.contains(&News::Ended(OWNER)));
    assert!(t.own.axes().is_none());
    let late = |epoch| ControlIn {
        from: DRIVER,
        epoch,
        body: Body::Drive(Drive {
            seq: 9999,
            axes: Axes {
                throttle: 1.0,
                ..Default::default()
            },
            ..Default::default()
        }),
    };
    t.own.input(late(n));
    t.own.offer(DRIVER);
    t.own.input(late(n));
    assert!(t.own.axes().is_none());
    // nor does an old yes start the new one, or an old end stop it
    assert_eq!(t.own.hear(DRIVER, Word::Yes, n), None);
    assert_eq!(t.own.hear(DRIVER, Word::Leave, n), None);
    assert_eq!(t.own.peer(), Some(DRIVER));
    // and nobody else's yes
    let now = n + 2;
    assert_eq!(t.own.hear(3, Word::Yes, now), None);
    assert_eq!(t.own.driver(), None);
}

#[test]
fn a_no_and_no_answer_leave_the_bus_with_its_owner() {
    let mut t = Two::default();
    t.own.offer(DRIVER);
    t.run(0.1);
    let said = t.drv.answer(false).say;
    assert_eq!(said.len(), 1);
    // (that no was lost: the next offer is answered with another)
    t.news.clear();
    t.run(1.5);
    assert_eq!(t.news, [News::Refused(DRIVER)]);
    t.own.offer(DRIVER);
    t.news.clear();
    t.cut = true;
    t.run(OFFER + 1.0);
    assert_eq!(t.news, [News::Refused(DRIVER)]);
    assert_eq!(t.own.peer(), None);
}

#[test]
fn the_driver_gets_up_and_the_lines_read_back() {
    let mut t = Two::driving();
    assert_eq!(t.drv.end(), Some(News::Ended(OWNER)));
    assert!(!t.drv.press("a", true));
    t.run(1.0);
    assert_eq!(t.news, [News::Ended(DRIVER)]);
    for (word, _) in WORDS {
        assert_eq!(parse(&line(word, 77)), Some((word, 77)));
    }
    for bad in [
        "drive",
        "drive go",
        "drive go 0",
        "drive go x",
        "drive x 1",
        "go 1",
    ] {
        assert_eq!(parse(bad), None, "{bad}");
    }
}

#[test]
fn two_lendings_of_one_number_the_two_ways_end_apart() {
    // (both games number from the time of day: begun in one second, they count alike)
    let mut own = Lending {
        n: 6,
        ..Default::default()
    };
    assert!(own.offer(DRIVER));
    own.hear(DRIVER, Word::Yes, 7);
    let mut drv = Borrowing::default();
    drv.hear(DRIVER, Word::Offer, 7);
    drv.answer(true);
    assert_eq!(drv.hear(DRIVER, Word::Go, 7), Some(News::Driving(DRIVER)));
    // the other's end of theirs, and them getting up from ours
    assert_eq!(own.hear(DRIVER, Word::End, 7), None);
    assert_eq!(drv.hear(DRIVER, Word::Leave, 7), None);
    assert!(drv.driving() && own.driver() == Some(DRIVER));
    assert_eq!(own.hear(DRIVER, Word::Leave, 7), Some(News::Ended(DRIVER)));
    assert_eq!(drv.hear(DRIVER, Word::End, 7), Some(News::Ended(DRIVER)));
    // each says its own word
    own.offer(DRIVER);
    own.end();
    let said = |told: Told| told.say.into_iter().map(|s| s.1).collect::<Vec<_>>();
    assert_eq!(said(own.step(1.0)), ["drive end 8"]);
    drv.hear(DRIVER, Word::Offer, 9);
    drv.end();
    assert_eq!(said(drv.step(1.0, Axes::default()).0), ["drive leave 9"]);
}

/// What the owner's game works, and in which step, when all of it comes at once.
fn worked_at(own: &mut Lending, said: &[(&str, bool)], seq: u32) -> Vec<(u32, String, bool)> {
    let events = said.iter().map(|(name, down)| Event {
        down: *down,
        name: name.to_string(),
    });
    own.input(ControlIn {
        from: DRIVER,
        epoch: own.n,
        body: Body::Drive(Drive {
            seq,
            first: own.inbox.reply().events + 1,
            events: events.collect(),
            ..Default::default()
        }),
    });
    let mut worked = Vec::new();
    for k in 0..30 {
        worked.extend((own.take_events().into_iter()).map(|e| (k, e.name, e.down)));
        own.step(DT);
    }
    worked
}

#[test]
fn a_press_that_comes_with_its_release_lasts_as_long_as_it_was_held() {
    let mut own = Two::driving().own;
    let at = |k: u32, name: &str, down| (k, name.to_string(), down);
    let held = held_for("bell", 0.1).unwrap();
    let said = [
        ("bell", true),
        (&*held, false),
        ("bell", false),
        ("horn", true),
        ("horn", false),
    ];
    // (a press is never late, nor is any other switch, and a tap of no length is one)
    assert_eq!(
        worked_at(&mut own, &said, 1000),
        [
            at(0, "bell", true),
            at(0, "horn", true),
            at(0, "horn", false),
            at(6, "bell", false),
        ]
    );
    // pressed twice: each press with its release, in order
    let twice = [&said[..3], &said[..3]].concat();
    let worked = worked_at(&mut own, &twice, 1001);
    let downs: Vec<_> = worked.iter().map(|w| (w.0, w.2)).collect();
    assert_eq!(downs, [(0, true), (6, false), (6, true), (12, false)]);
    // the mouse's: a second switch waits for its hand to be off the first
    let held = held_for("@m0 a", 9.0).unwrap();
    let mouse = [
        ("@m0 a", true),
        (&*held, false),
        ("@m0 a", false),
        ("@m0 b", true),
    ];
    let worked = worked_at(&mut own, &mouse, 1002);
    let most = (PRESSED / DT).round() as u32;
    assert_eq!(
        worked,
        [
            at(0, "@m0 a", true),
            at(most, "@m0 a", false),
            at(most, "@m0 b", true)
        ]
    );
}

#[test]
fn one_that_was_held_long_enough_is_let_go_at_once_and_all_when_it_is_over() {
    let mut own = Two::driving().own;
    assert_eq!(worked_at(&mut own, &[("bell", true)], 1000).len(), 1);
    let held = held_for("bell", 0.5).unwrap();
    let worked = worked_at(&mut own, &[(&held, false), ("bell", false)], 1001);
    assert_eq!(worked, [(0, "bell".to_string(), false)]);
    let said = [("bell", true), (&*held, false), ("bell", false)];
    own.input(ControlIn {
        from: DRIVER,
        epoch: own.n,
        body: Body::Drive(Drive {
            seq: 1002,
            first: own.inbox.reply().events + 1,
            events: (said.iter())
                .map(|(n, down)| Event {
                    down: *down,
                    name: n.to_string(),
                })
                .collect(),
            ..Default::default()
        }),
    });
    assert_eq!(own.take_events().len(), 1);
    own.end();
    let last = own.take_events();
    assert!(!last.is_empty() && last.iter().all(|e| e.name == "bell" && !e.down));
}
