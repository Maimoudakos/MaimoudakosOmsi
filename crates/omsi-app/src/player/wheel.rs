//! A switch worked at the wheel of this bus by another player (`omsi_lan::shared_wheel`).

use super::{ClickTarget, Player, QueuedTriggerRelease};
use glam::DVec3;
pub(crate) use omsi_lan::shared_wheel::*;

/// How the driver of `v` sees out of it: `look` is where their eyes turn (yaw from straight
/// ahead, and pitch).
pub(crate) fn seat_view(
    v: &omsi_sim::VehicleInstance,
    look: (f32, f32),
) -> Option<(DVec3, f32, f32, f32)> {
    let seen = omsi_vehicle::Camera {
        yaw: look.0,
        pitch: look.1,
        ..seat_camera(v)?.clone()
    };
    let (eye, yaw, pitch, roll) = v.camera_world_full(&seen);
    let nudge = v.body_rotation().transform_vector3(super::EYE_NUDGE);
    Some((eye + nudge.as_dvec3(), yaw, pitch, roll))
}

/// The camera OMSI puts at the driver's eyes.
pub(crate) fn seat_camera(v: &omsi_sim::VehicleInstance) -> Option<&omsi_vehicle::Camera> {
    let (cams, std) = (&v.ty.def.cameras_driver, v.ty.def.camera_std);
    cams.get(std).or(cams.first())
}

impl Player {
    /// The driver's mouse on a switch of this bus.
    pub(crate) fn hand_from_afar(&mut self, hand: Hand, down: bool) {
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
            self.drag(x, y);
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

#[cfg(test)]
#[path = "wheel_tests.rs"]
mod tests;
