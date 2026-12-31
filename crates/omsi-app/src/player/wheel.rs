//! A switch worked at the wheel of this bus by another player (`omsi_lan::shared_wheel`).

use super::{Player, QueuedTriggerRelease};
pub(crate) use omsi_lan::shared_wheel::*;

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
