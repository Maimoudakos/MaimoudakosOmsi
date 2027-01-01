//! The views of another player's bus while we drive it: its own driver's, passengers' and
//! outside cameras. This player's own bus keeps the views it was left with.

use super::Wheel;
use omsi_sim::VehicleInstance;

/// Where the bus driven is seen from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shot {
    /// Out of the driver's eyes.
    #[default]
    Seat,
    /// One of its passenger cameras.
    Passenger(usize),
    /// Round it from outside.
    Outside,
    /// The cinematic camera.
    Cinema,
}

/// What a camera action made of it.
#[derive(Debug, Clone, PartialEq)]
pub enum View {
    /// Not one of these, or one that the game does by itself.
    Other,
    /// The camera flown over the map, which begins at that bus.
    Free,
    /// A view of that bus, and the text to show.
    Shown(Option<String>),
    /// ... and the driver looks where its camera does.
    Ahead(Option<String>),
}

#[derive(Debug, Default)]
pub(super) struct Shots {
    shot: Shot,
    /// The passenger camera last looked out of.
    passenger: usize,
    /// How the passenger's and the outside camera are turned (yaw, pitch).
    looks: [(f32, f32); 2],
    /// The driver's camera before that of the timetable or the ticket desk.
    before: Option<usize>,
}

/// How many passenger cameras `v` has, its coupled parts' included.
fn passenger_cameras(v: &VehicleInstance) -> usize {
    let coupled = v.trailers.iter().map(|t| t.ty.def.cameras_pax.len());
    v.ty.def.cameras_pax.len() + coupled.sum::<usize>()
}

/// The driver's camera of `v` for its timetable, or its ticket desk, counted from the
/// standard one.
fn special_camera(v: &VehicleInstance, timetable: bool) -> Option<usize> {
    let def = &v.ty.def;
    let n = def.cameras_driver.len();
    let k = if timetable {
        def.view_schedule
    } else {
        def.view_ticketselling
    };
    let all = super::seat_cameras(v);
    k.filter(|k| *k < n)
        .map(|k| (k + all - def.camera_std % n) % all)
}

impl Wheel {
    /// Where the bus driven is seen from; the own one's is the game's.
    pub fn shot(&self) -> Option<Shot> {
        self.lent.as_ref().map(|l| l.shots.shot)
    }

    /// The bus driven is seen from outside.
    pub fn outside(&self) -> bool {
        matches!(self.shot(), Some(Shot::Outside | Shot::Cinema))
    }

    /// How the camera shown is turned from where it points by itself.
    pub fn turned(&self) -> (f32, f32) {
        let l = self.lent.as_ref().map(|l| &l.shots);
        l.map_or((0.0, 0.0), |s| match s.shot {
            Shot::Passenger(_) => s.looks[0],
            _ => s.looks[1],
        })
    }

    /// Turn it (degrees), as the same camera of the own bus turns. False: it is the driver's
    /// head that turns, or no camera of that bus is shown.
    pub fn turn(&mut self, dx: f32, dy: f32) -> bool {
        let Some(s) = self.lent.as_mut().map(|l| &mut l.shots) else {
            return false;
        };
        let wrap = |yaw: f32| (yaw + 180.0).rem_euclid(360.0) - 180.0;
        match s.shot {
            Shot::Seat => return false,
            Shot::Passenger(_) => {
                let (yaw, pitch) = s.looks[0];
                s.looks[0] = (wrap(yaw + dx), (pitch - dy).clamp(-85.0, 85.0));
            }
            Shot::Outside | Shot::Cinema => {
                let (yaw, pitch) = s.looks[1];
                s.looks[1] = (wrap(yaw + dx), (pitch - dy).clamp(-60.0, 25.0));
            }
        }
        true
    }

    /// A camera action of the player who drives `v`; `free`: the camera over the map is shown.
    pub fn view(&mut self, v: &VehicleInstance, name: &str, free: bool) -> View {
        let Some(shot) = self.shot() else {
            return View::Other;
        };
        let back = name.ends_with("_inverse") || name == "view_interiorcam_minus";
        // (the order of the viewpoint key: driver, passenger, outside, map)
        let place = match shot {
            _ if free => 3,
            Shot::Seat => 0,
            Shot::Passenger(_) => 1,
            Shot::Outside | Shot::Cinema => 2,
        };
        let seats = passenger_cameras(v);
        let Some(l) = self.lent.as_mut() else {
            return View::Other;
        };
        let to = match name {
            "view_set_driver" | "view_driver" => 0,
            "view_set_passenger" | "view_passenger" => 1,
            "view_set_outside" | "view_outside" => 2,
            "view_set_map" | "view_set_ego" | "view_free" => 3,
            "view_toggle_viewpoint" | "view_toggle_viewpoint_inverse" => {
                (place + if back { 3 } else { 1 }) % 4
            }
            "view_toggle_interior" if place == 2 => 0,
            "view_toggle_interior" => 2,
            "view_cinema" => {
                l.shots.shot = match shot {
                    Shot::Cinema if !free => Shot::Outside,
                    _ => Shot::Cinema,
                };
                return View::Shown(None);
            }
            "view_set_schedule" | "view_set_ticketselling" | "timetable_camera" => {
                let timetable = name != "view_set_ticketselling";
                let Some(k) = special_camera(v, timetable) else {
                    // (the timetable opens all the same)
                    let none = match name {
                        "view_set_schedule" => None,
                        "timetable_camera" => Some("This bus has no timetable camera"),
                        _ => Some("This bus has no ticket desk camera"),
                    };
                    return View::Shown(none.map(Into::into));
                };
                let before = l.shots.before.take();
                l.cam = if place == 0 && l.cam == k {
                    before.unwrap_or(0)
                } else {
                    l.shots.before = Some(l.cam);
                    k
                };
                l.shots.shot = Shot::Seat;
                return View::Ahead(None);
            }
            "view_reset_direction" | "view_reset_all_directions" if place == 0 => {
                if name == "view_reset_all_directions" {
                    l.cam = 0;
                }
                return View::Ahead(None);
            }
            "view_reset_direction" | "view_reset_all_directions" if place < 3 => {
                l.shots.looks[place - 1] = (0.0, 0.0);
                return View::Shown(None);
            }
            "view_interiorcam_minus" | "view_interiorcam_plus" => {
                let step = |k: usize, n: usize| (k + if back { n - 1 } else { 1 }) % n;
                return match (place, super::seat_cameras(v)) {
                    (0, n) if n > 1 => {
                        l.cam = step(l.cam, n);
                        View::Ahead(Some(format!("Driver camera {} of {n}", l.cam + 1)))
                    }
                    (1, _) if seats > 1 => {
                        let k = step(l.shots.passenger % seats, seats);
                        (l.shots.passenger, l.shots.shot) = (k, Shot::Passenger(k));
                        l.shots.looks[0] = (0.0, 0.0);
                        let text = format!("Passenger camera {} of {seats}", k + 1);
                        View::Shown(Some(text))
                    }
                    _ => View::Shown(None),
                };
            }
            _ => return View::Other,
        };
        l.shots.shot = match to {
            0 => Shot::Seat,
            // (a bus without one shows itself from outside, as the own one does)
            1 if seats > 0 => Shot::Passenger(l.shots.passenger % seats),
            3 => return View::Free,
            _ => Shot::Outside,
        };
        View::Shown(None)
    }
}

#[cfg(test)]
#[path = "shots_tests.rs"]
mod tests;
