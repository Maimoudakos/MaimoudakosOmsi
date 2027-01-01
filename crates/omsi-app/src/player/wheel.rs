//! A switch worked at the wheel of this bus by another player (`omsi_lan::shared_wheel`).

use super::{ClickTarget, Player, QueuedTriggerRelease};
use glam::DVec3;
pub(crate) use omsi_lan::shared_wheel::*;

/// How the driver of `v` sees out of it by its camera `choice`: `look` is where their eyes turn
/// (yaw from straight ahead, and pitch).
pub(crate) fn seat_view(
    v: &omsi_sim::VehicleInstance,
    choice: usize,
    look: (f32, f32),
) -> Option<(DVec3, f32, f32, f32)> {
    let (part, camera) = seat_camera(v, choice)?;
    let seen = omsi_vehicle::Camera {
        yaw: look.0,
        pitch: look.1,
        ..camera.clone()
    };
    if let Some(t) = part.and_then(|k| v.trailers.get(k)) {
        return Some(t.camera_world_full(&seen));
    }
    let (eye, yaw, pitch, roll) = v.camera_world_full(&seen);
    let nudge = v.body_rotation().transform_vector3(super::EYE_NUDGE);
    Some((eye + nudge.as_dvec3(), yaw, pitch, roll))
}

impl Player {
    /// Where the wheel of the bus this player drives is turned to, and how fast it goes (km/h).
    pub(crate) fn wheel_now(&self) -> (f32, f32) {
        let own = &self.vehicle.physics;
        (self.wheel.driven()).unwrap_or((own.controls.steering, own.velocity_kmh()))
    }

    /// A driver's camera key at the wheel of another player's bus `v`: the camera there and the
    /// walker's eyes `f`, and nothing of this bus. The text to show, if any.
    pub(crate) fn turn_camera_afar(
        &mut self,
        f: &mut crate::on_foot::OnFoot,
        v: &omsi_sim::VehicleInstance,
        name: &str,
    ) -> Option<String> {
        let mut text = None;
        match name {
            "view_reset_direction" => {}
            "view_reset_all_directions" => self.wheel.first_camera(),
            _ => {
                let count = seat_cameras(v);
                let back = name == "view_interiorcam_minus";
                let k = self.wheel.next_camera(back, count)?;
                text = Some(format!("Driver camera {} of {count}", k + 1));
            }
        }
        let (_, c) = seat_camera(v, self.wheel.camera()?)?;
        f.look_ahead(c.yaw, c.pitch);
        text
    }

    /// What this bus's driver or the bus itself does to it, wherever its own player is: the
    /// pedals of one at the wheel of another's bus are that bus's, and stay as they are.
    pub(crate) fn for_this_bus(&mut self, work: impl FnOnce(&mut Self)) {
        let was = self.wheel.let_in(true);
        let theirs = (self.wheel.driven().is_some()).then(|| self.axes.clone());
        work(self);
        if let Some(axes) = theirs {
            self.axes = axes;
        }
        self.wheel.let_in(was);
    }

    /// The driver's mouse on a switch of this bus.
    pub(crate) fn hand_from_afar(&mut self, hand: Hand, down: bool) {
        self.for_this_bus(|p| p.move_hand(hand, down));
    }

    fn move_hand(&mut self, hand: Hand, down: bool) {
        match hand {
            Hand::Hold(part, event) if down => {
                self.wheel.hand = None;
                match self.switch_of(part, event) {
                    Some(target) => {
                        self.click_target(target);
                        self.wheel.hand = Some((0.0, 0.0));
                    }
                    None => log::warn!("LAN: no switch {event} here (part {part:?})"),
                }
            }
            Hand::Drag(x, y) => {
                if let Some(moved) = self.wheel.hand.as_mut() {
                    *moved = (moved.0 + x, moved.1 + y);
                }
            }
            Hand::Notch(by, event) => {
                if self.switch_of(None, event).is_some() {
                    self.wheel_event(event, by);
                }
            }
            // (one that is held no more was taken by this bus's own player)
            Hand::Hold(..) | Hand::Keep => {
                if let Some((x, y)) = self.wheel.hand.take() {
                    if (x, y) != (0.0, 0.0) {
                        self.drag(x, y);
                    }
                    match hand {
                        Hand::Keep => self.release_keeping(),
                        _ => self.release(),
                    }
                }
            }
        }
    }

    /// Once a frame, after the scripts: a switch held is dragged, moved or not.
    pub(crate) fn drag_from_afar(&mut self) {
        if let Some((x, y)) = self.wheel.hand.as_mut().map(std::mem::take) {
            self.for_this_bus(|p| p.drag(x, y));
        }
    }

    /// The mesh with mouse event `event` in a part of this bus, one that is seen if there is.
    fn switch_of(&self, part: Option<usize>, event: &str) -> Option<ClickTarget> {
        let (ty, props) = match part {
            None => (&self.vehicle.ty, &self.vehicle.mesh_props),
            Some(k) => {
                let t = self.vehicle.trailers.get(k)?;
                (&t.ty, &t.mesh_props)
            }
        };
        let named = |i: &usize| {
            let def = &ty.model.meshes[ty.meshes[*i].def_index];
            def.mouse_event.as_deref() == Some(event)
        };
        let i = (0..ty.meshes.len())
            .filter(named)
            .max_by_key(|&i| (props[i].visible, std::cmp::Reverse(i)))?;
        Some(part.map_or(ClickTarget::Bus(i), |k| ClickTarget::Trailer(k, i)))
    }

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
            self.for_this_bus(|p| drop(p.action(name, down)));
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

#[cfg(test)]
#[path = "wheel_tests.rs"]
mod tests;
