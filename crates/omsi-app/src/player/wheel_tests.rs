use super::*;
use omsi_net::control::Axes;

const DT: f32 = 1.0 / 60.0;

/// A bus that counts what its switches are told.
fn bus() -> Player {
    let vehicle = crate::schedule::tests::script_test_vehicle(
        "{trigger:horn}\n(L.L.horn) 1 + (S.L.horn)\n{end}\n\
         {trigger:horn_off}\n(L.L.horn_offs) 1 + (S.L.horn_offs)\n{end}\n\
         {trigger:throttle}\n(L.L.notch) 1 + (S.L.notch)\n{end}\n\
         {trigger:throttle_off}\n(L.L.offs) 1 + (S.L.offs)\n{end}\n",
        "horn\nhorn_offs\nnotch\noffs\n",
        "",
    );
    let kb = |action: &str, scan_code| omsi_content::KeyBinding {
        action: action.into(),
        scan_code,
        modifier: 0,
    };
    crate::spawn::test_player(vehicle, vec![kb("throttle", 72), kb("horn", 35)])
}

fn frame(p: &mut Player) {
    p.tick(DT, None, true, false, 0.0, true);
}

fn var(p: &Player, name: &str) -> f32 {
    p.vehicle.var(name).unwrap()
}

#[test]
fn the_keys_of_one_player_work_the_other_ones_bus_and_not_their_own() {
    let (mut own, mut other) = (bus(), bus());
    own.wheel.drive_other(20.0, 0.1);
    own.key(72, 0, true);
    own.key(35, 0, true);
    for _ in 0..60 {
        frame(&mut own);
        let (axes, out) = own.wheel.take_sent();
        other.wheel.set_afar(Some(axes));
        for (name, down) in out {
            other.work_from_afar(&name, down);
        }
        frame(&mut other);
    }
    let there = other.vehicle.physics.controls;
    assert!(there.throttle > 0.5 && there.brake == 0.0, "{there:?}");
    assert_eq!(var(&other, "horn"), 1.0);
    assert!(
        var(&other, "notch") >= 59.0,
        "a held pedal is told every frame"
    );
    let here = own.vehicle.physics.controls;
    assert!(here.throttle == 0.0 && here.brake == 1.0, "{here:?}");
    assert_eq!((var(&own, "horn"), var(&own, "notch")), (0.0, 0.0));
    // let go
    own.key(72, 0, false);
    own.key(35, 0, false);
    for (name, down) in own.wheel.take_sent().1 {
        other.work_from_afar(&name, down);
    }
    frame(&mut other);
    assert_eq!((var(&other, "horn_offs"), var(&other, "offs")), (1.0, 1.0));
    let told = var(&other, "notch");
    frame(&mut other);
    assert_eq!(var(&other, "notch"), told);
    assert_eq!((var(&own, "horn_offs"), var(&own, "offs")), (0.0, 0.0));
}

#[test]
fn a_key_held_from_before_is_let_go_on_its_own_bus_alone() {
    let mut own = bus();
    own.key(35, 0, true);
    own.wheel.drive_other(0.0, 0.1);
    own.key(35, 0, false);
    assert!(own.wheel.take_sent().1.is_empty());
}

#[test]
fn the_owners_brake_works_while_another_drives_and_their_throttle_does_not() {
    let mut p = bus();
    let driven = Axes {
        throttle: 0.6,
        steering: -0.4,
        ..Default::default()
    };
    p.wheel.set_afar(Some(driven));
    p.key(72, 0, true);
    frame(&mut p);
    let c = p.vehicle.physics.controls;
    assert_eq!((c.throttle, c.brake, c.steering), (0.6, 0.0, -0.4));
    p.engine_key(omsi_sim::EngineAction::Brake, true);
    for _ in 0..30 {
        frame(&mut p);
    }
    assert!(p.vehicle.physics.controls.brake > 0.2);
}

#[test]
fn a_bus_taken_back_brakes_until_a_pedal_is_pressed_anew() {
    let own = |throttle| Axes {
        throttle,
        ..Default::default()
    };
    let mut w = Wheel::default();
    w.set_afar(Some(own(1.0)));
    w.set_afar(None);
    // (the foot is still on it from before)
    let first = w.pedals(DT, own(1.0));
    assert!(first.0 == 0.0 && first.1 > 0.0 && first.1 < 0.05, "gently");
    for _ in 0..120 {
        w.pedals(DT, own(1.0));
    }
    assert_eq!(w.pedals(DT, own(1.0)), (0.0, 1.0));
    assert_eq!(w.pedals(DT, own(0.0)), (0.0, 1.0));
    assert_eq!(w.pedals(DT, own(0.4)), (0.4, 0.0));
    assert_eq!(w.pedals(DT, own(0.0)), (0.0, 0.0));
}

#[test]
fn the_games_own_switches_travel_too() {
    let mut p = bus();
    p.wheel.drive_other(0.0, 0.1);
    let fired = p.door_key(2);
    p.door_key_off(&fired);
    p.toggle_indicator(3);
    p.toggle_saloon_lights();
    p.high_beam_flash(true);
    p.high_beam_flash(false);
    let out = p.wheel.take_sent().1;
    let pressed: Vec<&str> = out.iter().filter(|e| e.1).map(|e| &*e.0).collect();
    assert_eq!(pressed, ["door_2", "blinker_warn_toggle", SALOON, FLASH]);
    assert_eq!(out.len(), 8, "each let go again: {out:?}");
}
