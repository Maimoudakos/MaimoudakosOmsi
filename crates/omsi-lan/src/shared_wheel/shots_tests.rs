use super::*;
use crate::game::{LanGame, tests::walker_remote};

fn camera() -> omsi_vehicle::Camera {
    Default::default()
}

/// A bus with so many cameras for its driver and its passengers, the second of the driver's
/// its standard one.
fn with_bus(driver: usize, passengers: usize, test: impl FnOnce(&mut Wheel, &VehicleInstance)) {
    let mut rv = walker_remote(&mut LanGame::default(), &Default::default());
    let def = &mut std::sync::Arc::make_mut(&mut rv.vehicle_mut().ty).def;
    def.cameras_driver = vec![camera(); driver];
    def.cameras_pax = vec![camera(); passengers];
    def.camera_std = usize::from(driver > 1);
    def.view_schedule = Some(0);
    let mut w = Wheel::default();
    w.drive_other(0.0, 0.1);
    test(&mut w, rv.vehicle());
}

#[test]
fn the_view_keys_are_those_of_the_bus_driven_and_of_no_other() {
    with_bus(3, 2, |w, bus| {
        let mut own = Wheel::default();
        assert_eq!(own.view(bus, "view_set_outside", false), View::Other);
        assert_eq!((own.shot(), own.outside()), (None, false));
        for (key, shot) in [
            ("view_set_outside", Shot::Outside),
            ("view_set_passenger", Shot::Passenger(0)),
            ("view_cinema", Shot::Cinema),
            ("view_cinema", Shot::Outside),
            ("view_toggle_interior", Shot::Seat),
            ("view_toggle_interior", Shot::Outside),
            ("view_set_driver", Shot::Seat),
        ] {
            assert_eq!(w.view(bus, key, false), View::Shown(None), "{key}");
            assert_eq!(w.shot(), Some(shot), "{key}");
        }
        assert_eq!(w.view(bus, "view_set_map", false), View::Free);
        assert_eq!(w.view(bus, "horn", false), View::Other);
        assert_eq!(w.view(bus, "view_toggle_route_arrows", false), View::Other);
        // the next ride begins in the seat
        w.view(bus, "view_set_outside", false);
        w.drive_own();
        w.drive_other(0.0, 0.1);
        assert_eq!(w.shot(), Some(Shot::Seat));
    });
}

#[test]
fn the_viewpoint_key_goes_round_as_in_the_own_bus() {
    with_bus(1, 1, |w, bus| {
        let (next, back) = ("view_toggle_viewpoint", "view_toggle_viewpoint_inverse");
        let round = [Shot::Passenger(0), Shot::Outside];
        for shot in round {
            w.view(bus, next, false);
            assert_eq!(w.shot(), Some(shot));
        }
        assert_eq!(w.view(bus, next, false), View::Free);
        w.view(bus, next, true);
        assert_eq!(w.shot(), Some(Shot::Seat));
        assert_eq!(w.view(bus, back, false), View::Free);
        w.view(bus, back, true);
        assert_eq!(w.shot(), Some(Shot::Outside));
    });
}

#[test]
fn a_bus_with_fewer_cameras_is_still_seen() {
    with_bus(0, 0, |w, bus| {
        w.view(bus, "view_set_passenger", false);
        assert_eq!(w.shot(), Some(Shot::Outside), "as the own bus is");
        for key in ["view_interiorcam_plus", "view_interiorcam_minus"] {
            assert_eq!(w.view(bus, key, false), View::Shown(None));
        }
        let none = w.view(bus, "timetable_camera", false);
        assert!(matches!(none, View::Shown(Some(_))), "{none:?}");
        assert_eq!(w.camera(), Some(0));
    });
}

#[test]
fn each_place_steps_through_its_own_cameras() {
    with_bus(3, 2, |w, bus| {
        let (next, back) = ("view_interiorcam_plus", "view_interiorcam_minus");
        let driver = [next, next, next, back].map(|k| {
            w.view(bus, k, false);
            w.camera()
        });
        assert_eq!(driver, [1, 2, 0, 2].map(Some));
        w.view(bus, "view_set_passenger", false);
        let seats = [next, next, back].map(|k| {
            w.view(bus, k, false);
            w.shot()
        });
        assert_eq!(seats, [1, 0, 1].map(|k| Some(Shot::Passenger(k))));
        // the seat looked out of last, and the driver's camera as it was
        w.view(bus, "view_set_driver", false);
        assert_eq!(w.camera(), Some(2));
        w.view(bus, "view_set_passenger", false);
        assert_eq!(w.shot(), Some(Shot::Passenger(1)));
        w.view(bus, "view_set_driver", false);
        w.view(bus, "view_reset_all_directions", false);
        assert_eq!(w.camera(), Some(0));
    });
}

#[test]
fn the_timetable_camera_goes_back_to_the_one_before() {
    with_bus(3, 0, |w, bus| {
        w.view(bus, "view_interiorcam_plus", false);
        w.view(bus, "view_set_outside", false);
        // (the file's first camera, two on from its second)
        let ahead = View::Ahead(None);
        assert_eq!(w.view(bus, "view_set_schedule", false), ahead);
        assert_eq!((w.camera(), w.shot()), (Some(2), Some(Shot::Seat)));
        assert_eq!(w.view(bus, "view_set_schedule", false), ahead);
        assert_eq!(w.camera(), Some(1));
        let none = w.view(bus, "view_set_ticketselling", false);
        assert!(matches!(none, View::Shown(Some(_))), "it has none");
        assert_eq!(w.camera(), Some(1));
    });
}

#[test]
fn each_camera_keeps_how_it_was_turned() {
    with_bus(1, 1, |w, bus| {
        assert!(!w.turn(10.0, 0.0), "the driver turns their own head");
        w.view(bus, "view_set_outside", false);
        assert!(w.turn(190.0, 90.0));
        assert_eq!(w.turned(), (-170.0, -60.0));
        w.view(bus, "view_set_passenger", false);
        assert_eq!(w.turned(), (0.0, 0.0));
        w.turn(20.0, -10.0);
        w.view(bus, "view_set_outside", false);
        assert_eq!(w.turned(), (-170.0, -60.0));
        w.view(bus, "view_reset_direction", false);
        assert_eq!(w.turned(), (0.0, 0.0));
        w.view(bus, "view_set_passenger", false);
        assert_eq!(w.turned(), (20.0, 10.0));
    });
}
