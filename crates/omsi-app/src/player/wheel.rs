//! Two players and one bus (`omsi_lan::control`): another player's wheel, pedals and switches
//! work this bus, or this player's work another's while this bus stands braked.

use super::{Player, QueuedTriggerRelease};
use omsi_net::control::Axes;

/// A bus nobody has a foot on is braked over this long (s).
const BRAKING: f32 = 1.5;
/// A pedal below this is let go.
const AT_REST: f32 = 0.05;

/// What a driver does in the game and not in the bus's script, as it goes to the owner's game.
pub(crate) const SERVICE: &str = "@service";
pub(crate) const GEAR_UP: &str = "@gear_up";
pub(crate) const GEAR_DOWN: &str = "@gear_down";
pub(crate) const SALOON: &str = "@saloon";
pub(crate) const FLASH: &str = "@flash";

/// Who works this bus, when it is not simply its own player.
#[derive(Default)]
pub(crate) struct Wheel {
    /// Another player's wheel and pedals: these drive the bus, and of the own player's the
    /// brake alone counts.
    pub(crate) afar: Option<Axes>,
    lent: Option<Away>,
    hold: Option<Hold>,
}

/// This player at the wheel of another's bus.
#[derive(Default)]
pub(super) struct Away {
    /// That bus's speed (km/h) and tightest curvature, which the keys' steering goes by.
    kmh: f32,
    lock: f32,
    axes: Axes,
    /// The switches worked since they were last taken, and those held down.
    out: Vec<(String, bool)>,
    held: Vec<String>,
}

/// The bus come back to its own player: braked until they press a pedal that was let go.
struct Hold {
    brake: f32,
    /// The throttle and the brake have been let go since.
    rested: [bool; 2],
}

impl Away {
    fn work(&mut self, name: &str, down: bool) {
        let at = self.held.iter().position(|h| h.eq_ignore_ascii_case(name));
        match (down, at) {
            (true, None) => self.held.push(name.to_string()),
            // (pressed before we took that wheel: it was this bus's)
            (false, None) => return,
            (false, Some(k)) => drop(self.held.swap_remove(k)),
            (true, Some(_)) => {}
        }
        self.out.push((name.to_string(), down));
    }
}

impl Wheel {
    /// This player drives another's bus.
    pub(crate) fn away(&self) -> bool {
        self.lent.is_some()
    }

    /// The switch goes to the bus driven when that is another player's. False: it is ours.
    pub(crate) fn sent(&mut self, name: &str, down: bool) -> bool {
        match self.lent.as_mut() {
            Some(l) => l.work(name, down),
            None => return false,
        }
        true
    }

    /// The same for one pressed and let go at once.
    pub(crate) fn sent_tap(&mut self, name: &str) -> bool {
        self.sent(name, true) && self.sent(name, false)
    }

    /// Take the wheel of another's bus, at this speed and with this tightest curvature (each
    /// frame). The caller lets go of this bus's keys first.
    pub(crate) fn drive_other(&mut self, kmh: f32, lock: f32) {
        let l = self.lent.get_or_insert_with(Default::default);
        (l.kmh, l.lock) = (kmh, lock);
    }

    /// Back at the own wheel.
    pub(crate) fn drive_own(&mut self) {
        if self.lent.take().is_some() {
            self.hold(1.0);
        }
    }

    /// Where the wheel and the pedals are for the bus driven, and the switches worked.
    pub(crate) fn take_sent(&mut self) -> (Axes, Vec<(String, bool)>) {
        let l = self.lent.as_mut();
        l.map_or_else(Default::default, |l| (l.axes, std::mem::take(&mut l.out)))
    }

    /// What drives the bus from afar this frame; the own player gets it back braked.
    pub(crate) fn set_afar(&mut self, axes: Option<Axes>) {
        if let (Some(was), None) = (self.afar, axes) {
            self.hold(was.brake);
        }
        self.afar = axes;
    }

    fn hold(&mut self, brake: f32) {
        self.hold = Some(Hold {
            brake,
            rested: [false; 2],
        });
    }

    /// The other bus out of this player's hands for a moment (None), and back.
    pub(super) fn aside(&mut self, lent: Option<Away>) -> Option<Away> {
        std::mem::replace(&mut self.lent, lent)
    }

    /// The speed and the curvature the steering keys go by.
    pub(super) fn steers(&self) -> Option<(f32, f32)> {
        self.lent.as_ref().map(|l| (l.kmh, l.lock))
    }

    /// The pedals that work this bus, of its player's (`own`, the clutch and the wheel in it
    /// for the bus they may drive instead).
    pub(super) fn pedals(&mut self, dt: f32, own: Axes) -> (f32, f32) {
        if let Some(l) = self.lent.as_mut() {
            l.axes = own;
            return (0.0, 1.0);
        }
        if let Some(a) = self.afar {
            return (a.throttle, a.brake.max(own.brake));
        }
        if let Some(h) = self.hold.as_mut() {
            let mut pressed = false;
            for (v, rested) in [own.throttle, own.brake].into_iter().zip(&mut h.rested) {
                pressed |= *rested && v > AT_REST;
                *rested |= v <= AT_REST;
            }
            if !pressed {
                h.brake = (h.brake + dt / BRAKING).min(1.0);
                return (0.0, h.brake);
            }
            self.hold = None;
        }
        (own.throttle, own.brake)
    }

    /// The clutch and the steering that work this bus.
    pub(super) fn rest(&self, clutch: f32, steering: f32) -> (f32, f32) {
        match self.afar {
            Some(a) => (a.clutch.max(clutch), a.steering),
            None => (clutch, steering),
        }
    }
}

impl Player {
    /// A switch another player worked at the wheel of this bus.
    pub(crate) fn work_from_afar(&mut self, name: &str, down: bool) {
        let engine = omsi_sim::engine_action(name);
        // (as a key bound to it here is told every frame while it is held)
        let held = self.bindings.iter().any(|b| {
            b.modifier & omsi_content::input::KEY_HOLD != 0 && b.action.eq_ignore_ascii_case(name)
        });
        let key = afar_key(name);
        if down && (held || engine.is_some()) {
            self.held_repeat.press(key, vec![name.to_string()]);
        } else {
            self.held_repeat.release(key);
        }
        let Some(engine) = engine else {
            self.action(name, down);
            return;
        };
        if down {
            // (the pedal comes with the axes: this is the script's own trigger of it)
            if self.vehicle.trigger(name) {
                self.mark_momentary_trigger(name);
            }
        } else if self.take_momentary_frame_marker(name) {
            self.queued_trigger_releases
                .push(QueuedTriggerRelease::Engine(engine));
        } else {
            self.vehicle.trigger(&format!("{name}_off"));
        }
    }
}

/// A number for a switch among the keys' scan codes, which are positive.
fn afar_key(name: &str) -> i32 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut h);
    h.finish() as i32 | i32::MIN
}

#[cfg(test)]
#[path = "wheel_tests.rs"]
mod tests;
