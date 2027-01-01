use super::*;
use crate::on_foot::{OnFootCx, Then};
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
        app.net.wheel.offer(None, DRIVER, Some(p.uid));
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

fn horn_event() -> Vec<Event> {
    vec![Event {
        down: true,
        name: "horn".into(),
    }]
}

#[test]
fn the_driver_works_the_bus_until_the_owner_takes_it_back() {
    lent(|app, n| {
        // nothing before the driver said yes
        drive(app, n, 1, 1.0, horn_event());
        app.tick_wheel(0.016);
        assert!(app.player.as_ref().unwrap().wheel.afar.is_none());
        app.wheel_word(DRIVER, Word::Yes, n);
        drive(app, n, 1, 1.0, horn_event());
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
        drive(app, n, 1, 1.0, horn_event());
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
        assert_eq!(app.wheel_lines(3), []);
        assert_eq!(app.wheel_lines(DRIVER).len(), 1, "to take it back");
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

/// The driver of our bus has it, and moves its pedals.
fn driven(app: &mut App, n: u32) {
    app.wheel_word(DRIVER, Word::Yes, n);
    drive(app, n, 1, 0.5, vec![]);
    app.tick_wheel(0.016);
}

fn press_g(app: &mut App) {
    use winit::keyboard::KeyCode;
    assert!(app.foot_key(KeyCode::KeyG, true, false, false, false));
}

/// A cab one gets into with G from beside it, as the app's player stands after getting up.
fn with_a_cab(app: &mut App) {
    let p = app.player.as_mut().unwrap();
    let def = &mut std::sync::Arc::make_mut(&mut p.vehicle.ty).def;
    def.bounding_box = Some([2.4, 30.0, 3.4, 0.0, 0.0, 1.7]);
    def.cameras_driver = vec![omsi_vehicle::Camera {
        pos: [0.0, 9.0, 2.6],
        ..Default::default()
    }];
}

#[test]
fn the_seat_is_the_drivers_until_the_bus_is_taken_back() {
    lent(|app, n| {
        with_a_cab(app);
        assert!(!app.settings.get_up, "the setting is about getting up");
        app.tick_wheel(0.016);
        assert!(app.session.on_foot.is_none(), "only offered: they sit");
        driven(app, n);
        let said = app.service_msg.as_ref().unwrap().0.clone();
        assert!(said.contains("drives your bus now"), "{said}");
        assert!(app.session.on_foot.is_some() && app.view == "foot");
        // by the cab, from the menu, and at the end of a walk that was under way
        press_g(app);
        assert!(app.session.on_foot.as_ref().unwrap().transit.is_none());
        let said = app.service_msg.as_ref().unwrap().0.clone();
        assert_eq!(said, wheel::SEAT_TAKEN);
        app.back_to_bus();
        for then in [Then::Wheel, Then::RearCab(0)] {
            app.session.on_foot.as_mut().unwrap().arrive = Some(then);
            crate::on_foot::tick(&mut OnFootCx::of(&mut app.parts()), 0.016);
            assert!(app.session.on_foot.is_some(), "{then:?}");
        }
        for view in ["view_set_driver", "view_set_passenger"] {
            assert!(app.game_action(view));
            assert_eq!(app.view, "foot", "{view}");
        }
        // whatever else put them there
        app.session.on_foot = None;
        app.tick_wheel(0.016);
        assert!(app.session.on_foot.is_some());
        app.wheel_do("back", DRIVER);
        assert!(app.session.on_foot.is_none() && app.view == "driver");
        app.tick_wheel(0.016);
        assert!(app.session.on_foot.is_none());
        assert!(app.player.as_ref().unwrap().wheel.afar.is_none());
    })
}

#[test]
fn the_seat_is_the_owners_again_when_the_driver_or_the_session_is_gone() {
    for session_over in [false, true] {
        lent(|app, n| {
            with_a_cab(app);
            driven(app, n);
            assert!(app.session.on_foot.is_some());
            if session_over {
                app.net.lan = None;
                app.tick_wheel(0.016);
            } else {
                // (the link fails: the bus brakes, and its seat is kept for a while)
                app.tick_wheel(2.0);
                assert!(app.net.wheel.lending.driver().is_some());
                assert!(app.session.on_foot.is_some());
                app.tick_wheel(20.0);
            }
            assert_eq!(app.net.wheel.lending.driver(), None);
            assert!(app.session.on_foot.is_none() && app.view == "driver");
        });
    }
}

#[test]
fn an_owner_who_was_on_foot_already_stays_there() {
    lent(|app, n| {
        with_a_cab(app);
        app.session.on_foot = Some(crate::on_foot::tests::walker());
        app.view = "foot".into();
        driven(app, n);
        app.wheel_do("back", DRIVER);
        assert!(app.session.on_foot.is_some() && app.view == "foot");
    })
}

#[test]
fn without_a_lending_one_gets_up_and_sits_down_as_ever() {
    lent(|app, _| {
        with_a_cab(app);
        app.net = Default::default();
        app.settings.get_up = true;
        app.tick_wheel(0.016);
        assert!(app.session.on_foot.is_none());
        app.get_up();
        assert!(app.session.on_foot.is_some());
        app.tick_wheel(0.016);
        press_g(app);
        assert!(app.session.on_foot.is_none());
    })
}

#[test]
fn the_owner_works_nothing_of_the_bus_they_lent() {
    lent(|app, n| {
        driven(app, n);
        let horn = |app: &App| app.player.as_ref().unwrap().vehicle.var("horn");
        // (the ways a key, a button of a controller, the screen and the menus take)
        app.vehicle_action("horn", true);
        app.vehicle_action("horn", false);
        app.vehicle_action("throttle", true);
        app.vehicle_action("brake", true);
        app.game_action_pressed("headlight_flash", true);
        app.toggle_cruise();
        app.shift_gear(true);
        app.toggle_service();
        let p = app.player.as_mut().unwrap();
        for _ in 0..30 {
            p.tick(0.016, None, true, false, 0.0, true);
        }
        let c = p.vehicle.physics.controls;
        assert_eq!((c.throttle, c.brake), (0.5, 0.0));
        assert_eq!(horn(app), Some(0.0));
        // while the driver's horn sounds
        drive(app, n, 2, 0.5, horn_event());
        app.tick_wheel(0.016);
        assert_eq!(horn(app), Some(1.0));
    })
}

#[test]
fn a_request_from_outside_our_bus_is_turned_down() {
    lent(|app, _| {
        app.wheel_do("back", DRIVER);
        app.wheel_word(3, Word::Ask, 9);
        assert!(!app.net.wheel.asking.wanted_by(3));
        assert_eq!(app.wheel_lines(3), []);
        assert_eq!(app.net.wheel.lending.peer(), None);
    })
}

/// The bus of player 2, which our player is in.
fn aboard_theirs(app: &mut App) {
    let bus = crate::humans::BusId::Ai(crate::humans::remote_bus_id(DRIVER));
    let mut walker = crate::on_foot::tests::walker();
    walker.inside = Some((bus, glam::Vec3::ZERO));
    app.session.on_foot = Some(walker);
    app.view = "foot".into();
}

/// ... and which they have lent us, under number `n`.
fn driving_theirs(app: &mut App, n: u32) {
    aboard_theirs(app);
    let w = &mut app.net.wheel.borrowing;
    w.hear(DRIVER, Word::Offer, n);
    w.answer(true);
    app.wheel_word(DRIVER, Word::Go, n);
    app.tick_wheel(0.016);
    assert_eq!(app.net.wheel.borrowing.owner(), Some(DRIVER));
}

fn tick(app: &mut App) -> omsi_sim::Controls {
    let p = app.player.as_mut().unwrap();
    p.tick(0.016, None, true, false, 0.0, true);
    p.vehicle.physics.controls
}

fn var(app: &App, name: &str) -> Option<f32> {
    app.player.as_ref().unwrap().vehicle.var(name)
}

#[test]
fn both_players_drive_each_others_bus_and_neither_works_the_wrong_one() {
    for lent_first in [true, false] {
        lent(|app, n| {
            with_a_cab(app);
            if lent_first {
                driven(app, n);
                driving_theirs(app, n);
            } else {
                // (their wheel first, under the very number of ours)
                driving_theirs(app, n);
                let p = app.player.as_mut().unwrap();
                p.axes.throttle_key = true;
                assert_eq!(tick(app).brake, 1.0, "ours stands braked meanwhile");
                driven(app, n);
                let held = app.player.as_ref().unwrap().axes.throttle_key;
                assert!(held, "the pedal of theirs is not let go for it");
            }
            assert!(app.session.on_foot.is_some() && app.view == "foot");
            // our pedals and wheel are for theirs, and their driver's for ours
            let p = app.player.as_mut().unwrap();
            p.axes.throttle_key = false;
            (p.axes.throttle, p.axes.brake, p.axes.steering) = (0.0, 1.0, 0.0);
            p.axes.pedal_hold = true;
            let c = tick(app);
            assert_eq!((c.throttle, c.brake), (0.5, 0.0));
            let p = app.player.as_mut().unwrap();
            assert_eq!(p.wheel.take_sent().0.brake, 1.0);
            // their switch works ours, and ours theirs
            app.vehicle_action("offs", true);
            drive(app, n, 2, 0.5, horn_event());
            app.tick_wheel(0.016);
            assert_eq!(var(app, "horn"), Some(1.0));
            let p = app.player.as_mut().unwrap();
            assert!(p.axes.brake > 0.99, "and our foot stays where it is");
            app.vehicle_action("horn", true);
            app.vehicle_action("horn", false);
            assert_eq!((var(app, "horn"), var(app, "offs")), (Some(1.0), Some(0.0)));
            let p = app.player.as_mut().unwrap();
            let sent = p.wheel.take_sent().1;
            let horn: Vec<_> = sent.iter().filter(|s| s.0 == "horn").map(|s| s.1).collect();
            assert_eq!(horn, [true, false]);
        });
    }
}

#[test]
fn each_of_two_rides_ends_without_the_other() {
    // ours taken back while we drive theirs: we stay at their wheel, and ours brakes
    lent(|app, n| {
        with_a_cab(app);
        driven(app, n);
        assert!(app.net.wheel.got_up);
        driving_theirs(app, n);
        app.wheel_do("back", DRIVER);
        assert_eq!(app.net.wheel.borrowing.owner(), Some(DRIVER));
        assert!(app.session.on_foot.is_some() && app.view == "foot");
        let p = app.player.as_ref().unwrap();
        assert!(p.wheel.away() && p.wheel.afar.is_none());
        for _ in 0..120 {
            tick(app);
        }
        let c = tick(app);
        assert_eq!((c.throttle, c.brake), (0.0, 1.0));
    });
    // theirs given back while they drive ours: they go on
    lent(|app, n| {
        with_a_cab(app);
        driven(app, n);
        driving_theirs(app, n);
        app.wheel_do("leave", DRIVER);
        assert_eq!(app.net.wheel.lending.driver(), Some(DRIVER));
        let c = tick(app);
        assert_eq!((c.throttle, c.brake), (0.5, 0.0));
        assert!(!app.player.as_ref().unwrap().wheel.away());
        app.back_to_bus();
        assert!(app.session.on_foot.is_some(), "the seat of ours is theirs");
        // (what we press now is kept from ours)
        app.vehicle_action("horn", true);
        assert_eq!(var(app, "horn"), Some(0.0));
    });
    // the session over: both, and nobody is taken out of the bus they are in
    lent(|app, n| {
        with_a_cab(app);
        driven(app, n);
        driving_theirs(app, n);
        app.net.lan = None;
        app.tick_wheel(0.016);
        let w = &app.net.wheel;
        assert_eq!((w.lending.peer(), w.borrowing.owner()), (None, None));
        assert!(app.session.on_foot.is_some());
        assert_eq!(tick(app).throttle, 0.0);
    });
}

/// Player 2's bus, 300 m from ours, with two cameras for its driver and one for its
/// passengers, and ours with others.
fn with_their_bus(app: &mut App) {
    let camera = |x: f32, yaw: f32, fov: f32| omsi_vehicle::Camera {
        pos: [x, 5.0, 2.0],
        yaw,
        fov,
        ..Default::default()
    };
    let mut bus = crate::schedule::tests::script_test_vehicle("", "", "");
    let def = &mut std::sync::Arc::make_mut(&mut bus.ty).def;
    def.cameras_driver = vec![camera(-0.6, 0.0, 50.0), camera(0.0, -40.0, 40.0)];
    def.cameras_pax = vec![camera(1.0, 90.0, 45.0)];
    bus.position = THERE;
    let pose = omsi_net::Pose {
        id: DRIVER,
        x: THERE.x,
        y: THERE.y,
        z: THERE.z,
        ..Default::default()
    };
    let theirs = omsi_lan::game::RemoteVehicle::new(&mut app.net.remotes, bus, &pose);
    app.net.remotes.remotes.insert(DRIVER, theirs);
    app.camera = Some(omsi_render::Camera {
        position: glam::DVec3::ZERO,
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        fov_deg: 60.0,
        near: 0.1,
        far: 6000.0,
    });
}

const THERE: glam::DVec3 = glam::DVec3::new(300.0, 0.0, 0.0);

/// One frame's camera: the eyes of the walker, then the view chosen.
fn seen(app: &mut App) -> omsi_render::Camera {
    let id = crate::humans::BusId::Ai(crate::humans::remote_bus_id(DRIVER));
    let f = app.session.on_foot.as_mut().unwrap();
    f.bus_turn = Some((id, 0.0));
    if f.cam == crate::on_foot::FootCam::First {
        let bus = app.net.remotes.remotes[&DRIVER].vehicle();
        let choice = app.player.as_ref().unwrap().wheel.camera().unwrap();
        f.see_from_wheel(bus, choice, |fov| fov, app.camera.as_mut());
    }
    app.shot_afar(0.016);
    *app.camera.as_ref().unwrap()
}

fn press(app: &mut App, code: winit::keyboard::KeyCode) {
    let on_foot = app.foot_key(code, true, false, false, false);
    let _ = on_foot || app.game_binding_key(None, code, true, false, false, false, false);
}

/// OMSI's own keys for the views.
fn view_keys(app: &mut App) {
    let keys = [
        ("view_set_driver", 59),
        ("view_set_passenger", 60),
        ("view_set_outside", 61),
        ("view_set_map", 62),
        ("view_reset_all_directions", 57),
        ("view_interiorcam_minus", 203),
        ("view_interiorcam_plus", 205),
    ];
    let key = |(action, scan_code): (&str, i32)| omsi_content::KeyBinding {
        action: action.into(),
        scan_code,
        modifier: 0,
    };
    app.input.game_keys = keys.map(key).to_vec();
}

#[test]
fn every_view_key_shows_the_bus_driven_and_leaves_the_own_one_alone() {
    use winit::keyboard::KeyCode::{F1, F2, F3, F4, Space};
    lent(|app, n| {
        with_a_cab(app);
        with_their_bus(app);
        view_keys(app);
        driving_theirs(app, n);
        let p = app.player.as_mut().unwrap();
        (p.cam_choice, p.vehicle.position) = ((1, 2), glam::DVec3::ZERO);
        app.cam.look = (12.0, 3.0);
        let there = |c: &omsi_render::Camera| (c.position - THERE).length();
        let seat = seen(app);
        for round in 0..2 {
            press(app, F3);
            let outside = seen(app);
            let far = there(&outside);
            assert!((8.0..40.0).contains(&far), "{round}: outside, {far} m off");
            assert!(app.outside_afar() && app.switch_afar().is_none());
            press(app, F2);
            let pax = seen(app);
            assert!(there(&pax) < 8.0 && (pax.yaw - 90.0).abs() < 0.1, "{pax:?}");
            press(app, F4);
            assert_eq!(app.view, "free");
            let map = seen(app);
            assert!(there(&map) < 100.0, "the free camera begins at theirs");
            press(app, F1);
            assert_eq!(app.view, "foot");
            let back = seen(app);
            assert_eq!((back.position, back.yaw), (seat.position, seat.yaw));
            let p = app.player.as_ref().unwrap();
            assert_eq!(p.cam_choice, (1, 2));
            assert_eq!(p.vehicle.position, glam::DVec3::ZERO);
            assert!(p.wheel.away(), "and we still drive");
        }
        assert_eq!(app.cam.look, (12.0, 3.0));
        // turned with the mouse, and ahead again
        press(app, F3);
        let (before, look) = (seen(app).yaw, app.session.on_foot.as_ref().unwrap().yaw);
        app.look_by(30.0, 0.0);
        let turned = (seen(app).yaw - before).rem_euclid(360.0);
        assert!((turned - 30.0).abs() < 0.1, "{turned}");
        assert_eq!(app.session.on_foot.as_ref().unwrap().yaw, look);
        press(app, Space);
        assert!((seen(app).yaw - before).abs() < 0.1);
        // the ride over, the keys are the walker's
        app.wheel_do("leave", DRIVER);
        assert!(!app.outside_afar());
        press(app, F3);
        assert_eq!(app.view, "foot");
    })
}

#[test]
fn the_camera_steps_turn_the_drivers_eyes_in_the_bus_driven() {
    use winit::keyboard::KeyCode::{ArrowLeft, ArrowRight, Space};
    lent(|app, n| {
        with_a_cab(app);
        with_their_bus(app);
        view_keys(app);
        driving_theirs(app, n);
        app.player.as_mut().unwrap().cam_choice = (2, 1);
        seen(app);
        let yaws = [ArrowRight, ArrowRight, ArrowLeft, Space].map(|code| {
            press(app, code);
            seen(app).yaw.rem_euclid(360.0).round()
        });
        assert_eq!(yaws, [320.0, 0.0, 320.0, 0.0]);
        assert_eq!(app.player.as_ref().unwrap().cam_choice, (2, 1));
    })
}

#[test]
fn the_views_of_the_own_bus_are_as_they_were() {
    lent(|app, _| {
        with_a_cab(app);
        app.wheel_do("back", DRIVER);
        app.view = "driver".into();
        for (action, view) in [
            ("view_set_outside", "outside"),
            ("view_set_passenger", "pax"),
            ("view_toggle_viewpoint", "outside"),
            ("view_toggle_interior", "driver"),
            ("view_set_map", "free"),
            ("view_set_driver", "driver"),
        ] {
            assert!(app.game_action(action));
            assert_eq!(app.view, view, "{action}");
            assert!(!app.outside_afar());
        }
    })
}

/// A flash tapped on a bus whose high beam is a plain toggle is a press and another one, the
/// second a frame later: kept out as the owner's own, it left the high beam on.
#[test]
fn the_drivers_high_beam_flash_goes_out_again() {
    lent(|app, n| {
        let uid = app.player.as_ref().unwrap().uid;
        let bus = crate::schedule::tests::script_test_vehicle(
            "{trigger:kw_fernlicht_toggle}\n(L.L.beam) ! (S.L.beam)\n{end}\n",
            "beam\nlights_fern\n",
            "",
        );
        app.player = Some(crate::spawn::test_player(bus, vec![]));
        app.player.as_mut().unwrap().uid = uid;
        app.wheel_word(DRIVER, Word::Yes, n);
        let name = crate::player::wheel::FLASH;
        for seq in 1..4 {
            let tap = [true, false].map(|down| Event {
                down,
                name: name.into(),
            });
            drive(app, n, seq, 0.0, if seq == 1 { tap.into() } else { vec![] });
            app.tick_wheel(0.2);
            tick(app);
        }
        assert_eq!(var(app, "beam"), Some(0.0));
    })
}

/// "As the bus": a wheel of 900 degrees turned the bus driven by the lock of our own one.
#[test]
fn a_controllers_wheel_turns_as_far_as_the_one_of_the_bus_driven() {
    lent(|app, n| {
        with_a_cab(app);
        with_their_bus(app);
        app.settings.wheel_lock = crate::settings::WHEEL_LOCK_BUS;
        app.settings.wheel_range = 900.0;
        let (own, lock) = (720.0, 1080.0);
        (app.player.as_mut().unwrap().vehicle).set_cab_wheel_rotation(own as u32);
        let theirs = app.net.remotes.remotes.get_mut(&DRIVER).unwrap();
        theirs.vehicle_mut().set_cab_wheel_rotation(lock as u32);
        let gain = |app: &mut App| {
            app.frame_controllers(0.016);
            app.input.controllers.as_ref().unwrap().steer_gain
        };
        assert!((gain(app) - 900.0 / own).abs() < 1e-3);
        driving_theirs(app, n);
        assert!((gain(app) - 900.0 / lock).abs() < 1e-3);
        app.wheel_do("leave", DRIVER);
        assert!((gain(app) - 900.0 / own).abs() < 1e-3);
    })
}
