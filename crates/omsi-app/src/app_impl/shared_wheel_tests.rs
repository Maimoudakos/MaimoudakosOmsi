use super::*;
use omsi_net::control::{Axes, Body, ControlIn, Drive, Event};

const DRIVER: u32 = 2;

/// The host's game with a bus, its wheel offered to player 2; the lending's number.
fn lent(test: impl FnOnce(&mut App, u32)) {
    use clap::Parser;
    crate::with_test_language("ENG", || {
        let mut app = crate::assemble_app(Args::parse_from(["openomsi"]), Default::default());
        let host = omsi_net::LanSession::host(0, "host", Default::default(), false).unwrap();
        app.net.lan = Some(host);
        let bus = crate::schedule::tests::script_test_vehicle(
            "{trigger:horn}\n(L.L.horn) 1 + (S.L.horn)\n{end}\n\
             {trigger:horn_off}\n(L.L.offs) 1 + (S.L.offs)\n{end}\n",
            "horn\noffs\n",
            "",
        );
        let p = crate::spawn::test_player(bus, vec![]);
        app.net.wheel.offer(DRIVER, Some(p.uid));
        app.player = Some(p);
        let said = app.net.wheel.lending.step(0.0).say;
        let (word, n) = omsi_lan::control::parse(&said[0].1).unwrap();
        assert_eq!(word, Word::Offer);
        test(&mut app, n);
    })
}

fn drive(app: &mut App, n: u32, seq: u32, throttle: f32, events: Vec<Event>) {
    app.net.wheel.lending.input(ControlIn {
        from: DRIVER,
        epoch: n,
        body: Body::Drive(Drive {
            seq,
            axes: Axes {
                throttle,
                ..Default::default()
            },
            first: 1,
            events,
            ..Default::default()
        }),
    });
}

fn horn() -> Vec<Event> {
    vec![Event {
        down: true,
        name: "horn".into(),
    }]
}

#[test]
fn the_driver_works_the_bus_until_the_owner_takes_it_back() {
    lent(|app, n| {
        // nothing before the driver said yes
        drive(app, n, 1, 1.0, horn());
        app.tick_wheel(0.016);
        assert!(app.player.as_ref().unwrap().wheel.afar.is_none());
        app.wheel_word(DRIVER, Word::Yes, n);
        drive(app, n, 1, 1.0, horn());
        app.tick_wheel(0.016);
        let p = app.player.as_mut().unwrap();
        p.tick(0.016, None, true, false, 0.0, true);
        assert_eq!(p.vehicle.physics.controls.throttle, 1.0);
        assert_eq!(p.vehicle.var("horn"), Some(1.0));
        // our own window loses the focus: their horn stays pressed
        app.input_lost();
        app.input_back();
        assert_eq!(app.player.as_ref().unwrap().vehicle.var("offs"), Some(0.0));
        app.wheel_do("back", DRIVER);
        let p = app.player.as_mut().unwrap();
        p.tick(0.016, None, true, false, 0.0, true);
        assert_eq!(p.vehicle.physics.controls.throttle, 0.0);
        assert!(p.vehicle.physics.controls.brake > 0.0);
        assert_eq!(p.vehicle.var("offs"), Some(1.0));
        drive(app, n, 2, 1.0, vec![]);
        app.tick_wheel(0.016);
        assert!(app.player.as_ref().unwrap().wheel.afar.is_none());
    })
}

#[test]
fn another_bus_and_the_end_of_the_session_end_the_lending() {
    lent(|app, n| {
        app.wheel_word(DRIVER, Word::Yes, n);
        drive(app, n, 1, 1.0, horn());
        app.player.as_mut().unwrap().uid = u64::MAX;
        app.tick_wheel(0.016);
        assert_eq!(app.net.wheel.lending.peer(), None);
        assert!(app.player.as_ref().unwrap().wheel.afar.is_none());
    });
    lent(|app, n| {
        app.wheel_word(DRIVER, Word::Yes, n);
        drive(app, n, 1, 1.0, vec![]);
        app.tick_wheel(0.016);
        assert!(app.player.as_ref().unwrap().wheel.afar.is_some());
        app.net.lan = None;
        app.tick_lan(0.016);
        assert!(app.player.as_ref().unwrap().wheel.afar.is_none());
        assert_eq!(app.net.wheel.lending.peer(), None);
    })
}

#[test]
fn an_offer_from_a_bus_we_are_not_in_is_refused() {
    lent(|app, _| {
        app.wheel_word(3, Word::Offer, 9);
        assert_eq!(app.net.wheel.borrowing.asked_by(), None);
        assert_eq!(app.net.wheel.lines(3, false), []);
        assert_eq!(
            app.net.wheel.lines(DRIVER, true).len(),
            1,
            "to take it back"
        );
    })
}

#[test]
fn a_switch_the_driver_holds_with_the_mouse_goes_up_when_the_bus_is_taken_back() {
    lent(|app, n| {
        let mut knob = crate::spawn::cabin_input_tests::player();
        knob.pressed_mesh = None;
        knob.uid = app.player.as_ref().unwrap().uid;
        app.player = Some(knob);
        app.wheel_word(DRIVER, Word::Yes, n);
        let sent = [("@m0 knob", true), ("@d0.0 10.0", false)];
        let events = sent.map(|(name, down)| Event {
            down,
            name: name.into(),
        });
        drive(app, n, 1, 0.0, events.into());
        app.tick_wheel(0.016);
        let p = app.player.as_mut().unwrap();
        assert_eq!(p.pressed_mesh, Some(0));
        p.settle_click();
        p.drag_from_afar();
        assert!((p.vehicle.var("value").unwrap() - 0.5).abs() < 1e-5);
        app.wheel_do("back", DRIVER);
        let p = app.player.as_ref().unwrap();
        assert!(p.pressed_mesh.is_none());
        assert_eq!(p.vehicle.var("releases"), Some(1.0));
    })
}

#[test]
fn a_click_without_a_bus_to_drive_holds_nothing() {
    lent(|app, _| {
        app.input.dragging = true;
        app.click_afar(true);
        assert!(!app.input.dragging);
        assert!(!app.notch_afar(1.0));
    })
}
