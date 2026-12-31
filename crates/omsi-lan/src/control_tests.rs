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
