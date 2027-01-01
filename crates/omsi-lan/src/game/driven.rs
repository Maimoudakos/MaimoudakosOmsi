//! The moving parts of a bus another player drives: its owner sends them to the driver as often
//! as the bus itself (`omsi_net::control::Parts`), so that the wheel, the needles and the
//! switches are drawn at the same moment as the bus, and not two of the slower samples behind.

use super::*;
use omsi_net::control::Parts;

/// Without news for this long, the parts are drawn from the slower samples again.
const LAPSE: Duration = Duration::from_millis(400);

/// What has come of them.
#[derive(Default)]
pub(super) struct Feed {
    at: Option<Instant>,
    /// The last moment told, and whether all that moved was in it.
    last: Option<(u32, bool)>,
}

impl Feed {
    pub(super) fn fresh(&self) -> bool {
        self.at.is_some_and(|at| at.elapsed() < LAPSE)
    }
}

/// The variables of our bus that are seen on it: what moves, lights up or is switched.
pub(super) fn seen<'a>(
    game: &'a mut LanGame,
    key: usize,
    vars: &crate::sync::VarTable,
    table: &SyncTable,
) -> &'a [u16] {
    if game.my_seen.0 != key {
        let shown: hashbrown::HashSet<VarId> = (table.animations.iter().copied())
            .chain(table.lamps.iter().chain(&table.switches).map(|l| l.1))
            .collect();
        let seen = |(i, id): (usize, &VarId)| shown.contains(id).then_some(i as u16);
        let all = vars.floats.iter().enumerate().filter_map(seen).collect();
        game.my_seen = (key, all);
    }
    &game.my_seen.1
}

impl RemoteVehicle {
    /// Their state as it is drawn now (see `crate::remote::PoseTrack::interpolated`).
    pub(super) fn interpolated(&mut self, now: f64) -> Option<Pose> {
        // (driven by us, the parts come with the bus and are drawn with it)
        let animation_gap = if self.table.animations.is_empty() || self.parts.fresh() {
            0.0
        } else {
            omsi_net::vars::AnimationSender::interval(self.table.animations.len()) as f64
        };
        self.track.min_delay = if animation_gap == 0.0 {
            0.0
        } else {
            animation_gap * 2.0 + 0.02
        };
        let pose = self.track.interpolated(now);
        self.animation_time = self.track.animation_time;
        pose
    }

    /// The parts of this bus at one moment, from its owner.
    pub(super) fn take_parts(&mut self, p: Parts) {
        let Some(t) = self.vars.as_ref().filter(|t| t.hash == p.table) else {
            return;
        };
        if self.stand_in || self.fallback {
            return;
        }
        let last = self.parts.last;
        // (the owner's clock goes back only when their game began anew)
        if last.is_some_and(|(ms, _)| p.sent_ms <= ms && ms - p.sent_ms < 30_000) {
            return;
        }
        for (index, value) in p.values {
            let Some(&id) = t.floats.get(index as usize) else {
                continue;
            };
            if id as usize >= self.vehicle.state.vars.len() || !value.is_finite() {
                continue;
            }
            if self.animations.ids.contains(&id) {
                // (it began to move after the last moment told: not spread over its rest)
                if let Some((ms, true)) = last {
                    self.animations.hold(id, ms);
                }
                if !self.animations.push(id, p.sent_ms, value) {
                    continue;
                }
            }
            self.synced.insert(id, value);
        }
        self.parts = Feed {
            at: Some(Instant::now()),
            last: Some((p.sent_ms, p.whole)),
        };
    }
}

#[cfg(test)]
#[path = "driven_tests.rs"]
mod tests;
