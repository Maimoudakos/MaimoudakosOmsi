use super::*;

const P: u8 = PROTOCOL as u8;

fn drive_of(data: &[u8]) -> Drive {
    match decode(data, P).expect("decodes").0.body {
        Body::Drive(d) => d,
        b => panic!("{b:?}"),
    }
}

#[test]
fn an_input_and_an_answer_round_trip_and_broken_ones_are_refused() {
    let mut input = Input {
        seq: 7,
        sent_ms: 99,
        axes: Axes {
            steering: -0.5,
            throttle: 1.0,
            brake: f32::NAN,
            clutch: 0.25,
        },
        ..Default::default()
    };
    assert!(input.outbox.push("a:kw_hupe", true));
    assert!(!input.outbox.push("", true) && !input.outbox.push("a\nb", true));
    assert!(!input.outbox.push(&"x".repeat(MAX_NAME + 1), true));
    let mut d = Vec::new();
    encode_drive(&mut d, 2, 3, 11, &input);
    let (got, _) = decode(&d, P).unwrap();
    assert_eq!((got.from, got.epoch), (2, 11));
    let Body::Drive(got) = got.body else { panic!() };
    assert!((got.axes.steering + 0.5).abs() < 1.0e-4 && got.axes.throttle == 1.0);
    assert!(got.axes.brake == 0.0 && (got.axes.clutch - 0.25).abs() < 1.0e-4);
    assert_eq!((got.seq, got.sent_ms, got.first), (7, 99, 1));
    let press = Event {
        down: true,
        name: "a:kw_hupe".into(),
    };
    assert_eq!(got.events, [press]);
    // every shorter one is refused, and what is appended
    for n in 0..d.len() {
        assert!(decode(&d[..n], P).is_none(), "{n}");
    }
    let mut long = d.clone();
    long.push(0);
    assert!(decode(&long, P).is_none() && decode(&d, P - 1).is_none());

    let reply = Reply {
        applied: 7,
        echo_ms: 99,
        events: 1,
    };
    encode_reply(&mut d, 3, 2, 11, &reply, b"state");
    let (got, state) = decode(&d, P).unwrap();
    assert_eq!((got.body, state), (Body::Reply(reply), &b"state"[..]));
    // nobody drives their own bus through the host, and player 0 is nobody
    encode_reply(&mut d, 3, 3, 11, &reply, &[]);
    assert!(decode(&d, P).is_none());
    encode_reply(&mut d, 0, 3, 11, &reply, &[]);
    assert!(decode(&d, P).is_none());
}

#[test]
fn a_full_outbox_still_fits_a_datagram_and_all_of_it_arrives() {
    let mut input = Input::default();
    for k in 0..MAX_WAITING {
        assert!(input.outbox.push(&format!("{k:0>80}"), k % 2 == 0));
    }
    assert!(!input.outbox.push("one more", true));
    let (mut inbox, mut got, mut d) = (Inbox::default(), Vec::new(), Vec::new());
    while !input.outbox.is_empty() {
        input.seq += 1;
        encode_drive(&mut d, 2, 3, 1, &input);
        assert!(d.len() <= MAX_DRIVE);
        got.extend(inbox.take(drive_of(&d)).unwrap());
        input.outbox.confirm(inbox.reply().events);
    }
    let names: Vec<String> = (0..MAX_WAITING).map(|k| format!("{k:0>80}")).collect();
    assert!(got.iter().map(|e| &e.name).eq(names.iter()));
}

/// A way for datagrams that comes late, loses some and stalls: takes, late (s), lost, stalls.
struct Way {
    is: [f64; 4],
    seed: u64,
    held: f64,
    on_it: Vec<(f64, Vec<u8>)>,
}

impl Way {
    fn new(is: [f64; 4], seed: u64) -> Way {
        let (held, on_it) = (0.0, Vec::new());
        Way {
            is,
            seed,
            held,
            on_it,
        }
    }

    fn random(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 11) as f64 / (1u64 << 53) as f64
    }

    fn send(&mut self, now: f64, data: &[u8]) {
        let [takes, late, lost, stalls] = self.is;
        // (the share of stalls is of 20 datagrams a second, as in the bus's own measurement)
        if self.random() < stalls / 3.0 {
            self.held = now + takes + 0.15;
        }
        let comes = (now + takes + late * self.random()).max(self.held);
        if self.random() >= lost {
            self.on_it.push((comes, data.to_vec()));
        }
    }

    /// What has come, in the order it came.
    fn take(&mut self, now: f64) -> Vec<Vec<u8>> {
        self.on_it.sort_by(|a, b| a.0.total_cmp(&b.0));
        let n = self.on_it.partition_point(|d| d.0 <= now);
        self.on_it.drain(..n).map(|d| d.1).collect()
    }
}

/// The links of `omsi-lan`'s measurement of the drawn bus.
const LINKS: [(&str, [f64; 4]); 6] = [
    ("clean", [0.02, 0.002, 0.0, 0.0]),
    ("internet", [0.04, 0.010, 0.002, 0.0]),
    ("wifi", [0.03, 0.030, 0.01, 0.0]),
    ("stalls", [0.03, 0.008, 0.002, 0.02]),
    ("mobile", [0.06, 0.080, 0.03, 0.01]),
    ("bad", [0.08, 0.150, 0.08, 0.02]),
];

#[derive(Debug)]
struct Felt {
    /// How old the applied input is, and how long a switch takes, in ms (median, 99th, worst).
    input: [f64; 3],
    switch: [f64; 3],
    bytes_a_second: f64,
}

fn shares(mut v: Vec<f64>) -> [f64; 3] {
    v.sort_by(f64::total_cmp);
    let at = |p: f64| v[((v.len() as f64 * p) as usize).min(v.len() - 1)] * 1000.0;
    [at(0.5), at(0.99), at(1.0)]
}

/// `presses` switches pressed and let go over a link at 60 frames a second, both ways.
fn over(link: [f64; 4], presses: usize) -> Felt {
    let (mut there, mut back) = (Way::new(link, 0x9E37_79B9), Way::new(link, 0x7F4A_7C15));
    let (mut input, mut inbox) = (Input::default(), Inbox::default());
    let (mut pressed, mut worked) = (Vec::new(), Vec::new());
    let (mut ages, mut waits, mut d) = (Vec::new(), Vec::new(), Vec::new());
    let (mut bytes, mut frame) = (0usize, 0usize);
    while worked.len() < presses * 2 {
        frame += 1;
        let now = frame as f64 / 60.0;
        // the driver's frame
        for data in back.take(now) {
            if let Some((c, _)) = decode(&data, P) {
                if let Body::Reply(r) = c.body {
                    input.outbox.confirm(r.events);
                }
            }
        }
        if frame.is_multiple_of(6) && pressed.len() < presses * 2 {
            let k = pressed.len() / 2;
            for down in [true, false] {
                assert!(input.outbox.push(&format!("a:switch_{k}"), down));
                pressed.push((now, down, k));
            }
        }
        input.seq += 1;
        input.sent_ms = (now * 1000.0) as u32;
        encode_drive(&mut d, 2, 3, 1, &input);
        bytes += d.len();
        there.send(now, &d);
        // the owner's, which works what has come with its next step
        for data in there.take(now) {
            for e in inbox.take(drive_of(&data)).into_iter().flatten() {
                let (at, down, k) = pressed[worked.len()];
                assert_eq!(
                    (e.down, e.name),
                    (down, format!("a:switch_{k}")),
                    "{link:?}"
                );
                waits.push(now + 1.0 / 60.0 - at);
                worked.push(());
            }
        }
        if frame > 60 {
            ages.push(now + 1.0 / 60.0 - inbox.reply().echo_ms as f64 / 1000.0);
        }
        encode_reply(&mut d, 3, 2, 1, &inbox.reply(), &[]);
        back.send(now, &d);
        assert!(frame < presses * 60, "it never ends: {link:?}");
    }
    Felt {
        input: shares(ages),
        switch: shares(waits),
        bytes_a_second: bytes as f64 / (frame as f64 / 60.0),
    }
}

#[test]
fn every_switch_is_worked_once_and_in_order_over_every_link() {
    for (name, link) in LINKS {
        let felt = over(link, 1000);
        // two frames and the way, half of the time
        let way = (link[0] + link[1]) * 1000.0;
        assert!(felt.input[0] <= way + 34.0, "{name}: {felt:?}");
        assert!(felt.switch[2] <= way + 400.0, "{name}: {felt:?}");
    }
}

/// `cargo test -p omsi-net --lib control -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, not a check"]
fn report() {
    for (name, link) in LINKS {
        let f = over(link, 10_000);
        println!(
            "{name:9} input {:4.0} / {:4.0} / {:4.0} ms, switch {:4.0} / {:4.0} / {:4.0} ms, {:.1} KB/s",
            f.input[0],
            f.input[1],
            f.input[2],
            f.switch[0],
            f.switch[1],
            f.switch[2],
            f.bytes_a_second / 1000.0
        );
    }
}

/// A session of the host and two or three clients, all in it.
fn session() -> [LanSession; 4] {
    let map = || crate::tests::world("m");
    let mut host = LanSession::host(0, "host", map(), true).unwrap();
    let port = host.local_addr().unwrap().port().to_string();
    let join = |name: &str| LanSession::join(&port, name, map(), Duration::from_secs(5)).unwrap();
    let mut all = [join("a"), join("b"), join("c")];
    for _ in 0..200 {
        host.tick(0.02, &crate::tests::pose(0.0));
        for (k, s) in all.iter_mut().enumerate() {
            s.tick(0.02, &crate::tests::pose(10.0 * (k + 1) as f64));
        }
        if all.iter().all(|s| s.connected && s.peers().count() == 3) {
            let [a, b, c] = all;
            return [host, a, b, c];
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("they never met");
}

#[test]
fn the_host_passes_the_input_to_the_owner_and_the_answer_to_the_driver_alone() {
    let mut all = session();
    // (the owner and the driver: two clients, then the host as either)
    for (owner, driver) in [(1usize, 2usize), (0, 2), (1, 0)] {
        let epoch = (owner * 4 + driver) as u32;
        let id = |k: usize, all: &[LanSession; 4]| all[k].my_id;
        let (own, drv) = (id(owner, &all), id(driver, &all));
        let (mut input, mut inbox) = (Input::default(), Inbox::default());
        input.axes.throttle = 0.5;
        input.outbox.push("a:kw_hupe", true);
        let (mut worked, mut fed) = (Vec::new(), 0);
        for step in 0..40 {
            all[driver].send_drive(own, epoch, &mut input);
            all[owner].answer_driver(Some((drv, epoch, inbox.reply())));
            for (k, s) in all.iter_mut().enumerate() {
                let x = if k == owner { step as f64 } else { 500.0 };
                s.tick(1.0 / 60.0, &crate::tests::pose(x));
            }
            // (a new moment for each: an answer goes once for each step of the bus)
            std::thread::sleep(Duration::from_millis(5));
            for (k, s) in all.iter_mut().enumerate() {
                for c in s.take_control() {
                    // (from the one before)
                    if c.epoch != epoch {
                        continue;
                    }
                    match c.body {
                        Body::Drive(d) => {
                            assert_eq!((k, c.from), (owner, drv));
                            worked.extend(inbox.take(d).into_iter().flatten());
                        }
                        Body::Reply(r) => {
                            assert_eq!((k, c.from), (driver, own));
                            input.outbox.confirm(r.events);
                            fed += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(worked.len(), 1, "{owner} {driver}");
        assert!((inbox.axes().throttle - 0.5).abs() < 1.0e-4 && input.outbox.is_empty());
        // three answers for each state the others get, with the bus's place in them
        assert!(fed > 30, "{fed}");
        let bus = all[driver].peers().find(|p| p.pose.id == own).unwrap();
        assert!(bus.pose.x > 30.0, "{}", bus.pose.x);
        all[owner].answer_driver(None);
    }
}

#[test]
fn nobody_sends_input_in_another_players_name() {
    let mut all = session();
    let (owner, thief) = (all[1].my_id, 3);
    let driver = all[2].my_id;
    let mut d = Vec::new();
    encode_drive(&mut d, driver, owner, 5, &Input::default());
    all[thief].send_control(&d, owner);
    for _ in 0..5 {
        for s in &mut all {
            s.tick(1.0 / 60.0, &crate::tests::pose(0.0));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(all.iter_mut().all(|s| s.take_control().is_empty()));
}

fn moved(m: &mut Moving, values: &[(u16, f32)]) -> (Vec<(u16, f32)>, bool) {
    let whole = m.tick((1, 5), values, 1.0 / 60.0).expect("due");
    (m.out.clone(), whole)
}

#[test]
fn only_what_moved_is_sent_and_said_often_enough_to_be_lost() {
    let mut m = Moving::default();
    // (all of it once, for whoever takes the wheel)
    for _ in 0..SAID {
        assert_eq!(moved(&mut m, &[(3, 0.0), (8, 1.0)]).0.len(), 2);
    }
    assert_eq!(moved(&mut m, &[(3, 0.0), (8, 1.0)]), (vec![], true));
    for _ in 0..SAID {
        let (out, whole) = moved(&mut m, &[(3, 0.0), (8, 2.0)]);
        assert!(whole && out == [(8, 2.0)]);
    }
    assert!(moved(&mut m, &[(3, 0.0), (8, 2.0)]).0.is_empty());
    // no oftener than sixty times a second, at any frame rate
    let sent = (0..240).filter(|_| m.tick((1, 5), &[(3, 0.0), (8, 2.0)], 1.0 / 240.0).is_some());
    assert!((59..=61).contains(&sent.count()));
    // another driver hears all of it again
    assert!(m.tick((2, 5), &[(3, 0.0), (8, 2.0)], 0.0).is_some());
    assert_eq!(m.out.len(), 2);
}

#[test]
fn more_parts_than_a_datagram_holds_take_turns() {
    let values: Vec<(u16, f32)> = (0..3 * MAX_PARTS as u16).map(|i| (i, 1.0)).collect();
    let (mut m, mut told) = (Moving::default(), std::collections::HashSet::new());
    for _ in 0..3 {
        let (out, whole) = moved(&mut m, &values);
        assert!(!whole && out.len() == MAX_PARTS);
        told.extend(out.iter().map(|v| v.0));
    }
    assert_eq!(told.len(), values.len());
}

#[test]
fn each_step_of_the_bus_is_told_once_at_any_frame_rate() {
    const TICK: f64 = 1000.0 / 60.0;
    for fps in [60.0f64, 59.94, 75.0, 144.0, 240.0] {
        let (mut pace, mut told) = (Pace::default(), Vec::new());
        let mut steps = std::collections::BTreeSet::new();
        for k in 1..(5.0 * fps) as u32 {
            // (a frame's moment, less the time since the last whole step)
            let ms = 1000.0 + k as f64 * 1000.0 / fps;
            let since = (ms - 1000.0) % TICK;
            let step = ((ms - since - 1000.0) / TICK).round() as u32;
            steps.insert(step);
            if pace.due(1.0 / fps as f32, (ms - since).round() as u32) {
                told.push(step);
            }
        }
        // (all that a frame saw, but for the first)
        let steps: Vec<_> = steps.into_iter().filter(|s| *s >= told[0]).collect();
        assert_eq!(told, steps, "{fps}");
    }
    // a bus that stands still in a pause is told of too, less often
    let mut pace = Pace::default();
    let told = (0..60).filter(|_| pace.due(1.0 / 60.0, 1000)).count();
    assert!((15..=31).contains(&told), "{told}");
}

#[test]
fn the_moving_parts_reach_the_driver_alone_and_as_often_as_the_answers() {
    let mut all = session();
    for (owner, driver) in [(1usize, 2usize), (0, 2), (1, 0)] {
        let epoch = (owner * 4 + driver) as u32;
        let (own, drv) = (all[owner].my_id, all[driver].my_id);
        let (mut got, mut answers) = (Vec::new(), 0);
        for step in 0..60 {
            let r = Reply::default();
            all[owner].answer_driver(Some((drv, epoch, r)));
            all[owner].send_parts(5, &[(1, 0.5), (4, step as f32)], 1.0 / 60.0);
            for s in &mut all {
                s.tick(1.0 / 60.0, &crate::tests::pose(0.0));
            }
            // (a new moment for each: an answer goes once for each step of the bus)
            std::thread::sleep(Duration::from_millis(5));
            for (k, s) in all.iter_mut().enumerate() {
                let parts = s.take_parts();
                assert!(parts.is_empty() || k == driver, "{k}");
                got.extend(parts);
                answers += s.take_control().len();
            }
        }
        assert!(got.len() > 50 && answers > 50, "{} {answers}", got.len());
        assert!(got.iter().all(|p| p.from == own && p.table == 5 && p.whole));
        assert_eq!(got[0].values.len(), 2);
        let last = got.last().unwrap();
        assert!(last.values.len() == 1 && last.values[0].1 > 50.0);
        assert!(got.windows(2).all(|w| w[0].sent_ms <= w[1].sent_ms));
        all[owner].answer_driver(None);
        assert!(!all[owner].is_driven());
    }
}

#[test]
fn broken_parts_are_refused() {
    let mut d = Vec::new();
    head(&mut d, 2, 3, 2, 1);
    d.extend(7u32.to_le_bytes());
    d.extend(5u32.to_le_bytes());
    d.extend([1, 1, 4, 0]);
    d.extend(0.5f32.to_le_bytes());
    let parts = decode_parts(&d, P).unwrap();
    assert_eq!((parts.sent_ms, parts.table), (7, 5));
    assert_eq!(parts.values, [(4, 0.5)]);
    assert!(decode(&d, P).is_none(), "no input and no answer");
    for n in 0..d.len() {
        assert!(decode_parts(&d[..n], P).is_none(), "{n}");
    }
    d.push(0);
    assert!(decode_parts(&d, P).is_none());
}
