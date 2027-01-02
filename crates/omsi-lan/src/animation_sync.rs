//! Timestamped model animation inputs, evaluated on the remote bus's playback clock.

use hashbrown::{HashMap, HashSet};
use omsi_script::{Program, VarId};
use std::collections::VecDeque;

/// Include every animation reference, including cockpit meshes and coupled sections.
/// Constants and unresolved names have no numeric variable to synchronize.
pub fn model_variables<'a>(
    program: &Program,
    models: impl Iterator<Item = &'a omsi_model::Model>,
) -> HashSet<VarId> {
    models
        .flat_map(|m| &m.meshes)
        .flat_map(|m| &m.animations)
        .filter_map(|a| {
            let name = a.variable.trim();
            if name.parse::<f32>().is_ok() {
                None
            } else {
                program.var(name)
            }
        })
        .collect()
}

/// How much of a variable is one whole turn of what it turns, for those that do nothing but
/// turn things (and all of them alike). Many scripts bring such an angle back into one turn: a
/// steering wheel goes from 359 degrees to 0.
pub fn whole_turns<'a>(
    program: &Program,
    models: impl Iterator<Item = &'a omsi_model::Model>,
) -> HashMap<VarId, f32> {
    let mut turns: HashMap<VarId, f32> = HashMap::new();
    for a in (models.flat_map(|m| &m.meshes)).flat_map(|m| &m.animations) {
        let Some(id) = program.var(a.variable.trim()) else {
            continue;
        };
        let turn = match a.kind {
            Some(omsi_model::AnimKind::Rot) => 360.0 / a.factor.abs(),
            _ => f32::NAN,
        };
        let known = turns.entry(id).or_insert(turn);
        if (*known - turn).abs() > turn * 0.001 || !turn.is_finite() {
            *known = f32::NAN;
        }
    }
    turns.retain(|_, turn| turn.is_finite());
    turns
}

/// Nothing in a bus that is turned goes faster than this (turns a second): what seems to has
/// been brought back into one turn.
const FASTEST: f64 = 3.0;

#[derive(Default)]
pub struct Animations {
    pub ids: HashSet<VarId>,
    /// See `whole_turns`.
    pub turns: HashMap<VarId, f32>,
    samples: HashMap<VarId, VecDeque<(f64, f32)>>,
}

impl Animations {
    pub fn new(ids: HashSet<VarId>) -> Self {
        Self {
            ids,
            ..Default::default()
        }
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    /// A delayed or duplicate datagram must never undo a newer sample. Different
    /// packets of the same snapshot may name different variables at the same instant.
    pub fn push(&mut self, id: VarId, ms: u32, value: f32) -> bool {
        if !self.ids.contains(&id) || ms == 0 || !value.is_finite() {
            return false;
        }
        let t = ms as f64 / 1000.0;
        let samples = self.samples.entry(id).or_default();
        if samples.back().is_some_and(|s| t <= s.0) {
            return false;
        }
        samples.push_back((t, value));
        // (the bus we drive sends sixty a second: enough of them for the slower ones' delay)
        while samples.len() > 40 {
            samples.pop_front();
        }
        true
    }

    /// The value has not changed up to this moment.
    pub fn hold(&mut self, id: VarId, ms: u32) {
        if let Some(&(_, value)) = self.samples.get(&id).and_then(|s| s.back()) {
            self.push(id, ms, value);
        }
    }

    /// The way from sample `a` to `b`. Of an angle that was brought back into one turn between
    /// the two, the way it went, not the whole turn back: a steering wheel spun round once
    /// backwards each time it passed there.
    fn way(&self, id: VarId, a: (f64, f32), b: (f64, f32)) -> f64 {
        let way = b.1 as f64 - a.1 as f64;
        let Some(turn) = self.turns.get(&id).map(|t| *t as f64) else {
            return way;
        };
        let short = way - (way / turn).round() * turn;
        let went = (FASTEST * (b.0 - a.0)).clamp(0.05, 0.25) * turn;
        if short.abs() <= went { short } else { way }
    }

    /// Stay within received states: do not guess beyond an endpoint (a door may stop
    /// or reverse).
    pub fn value(&self, id: VarId, t: Option<f64>) -> Option<f32> {
        let samples = self.samples.get(&id)?;
        let t = t?;
        let first = samples.front()?;
        if t <= first.0 {
            return Some(first.1);
        }
        for (a, b) in samples.iter().zip(samples.iter().skip(1)) {
            if t <= b.0 {
                let f = ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
                // (at the sample itself, its own value)
                if f >= 1.0 {
                    return Some(b.1);
                }
                return Some((a.1 as f64 + self.way(id, *a, *b) * f) as f32);
            }
        }
        samples.back().map(|s| s.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doors_interpolate_and_other_variables_stay_immediate() {
        let mut a = Animations::new([7].into_iter().collect());
        assert!(a.push(7, 1000, 0.0));
        assert!(a.push(7, 1200, 1.0));
        assert_eq!(a.value(7, Some(0.5)), Some(0.0));
        assert_eq!(a.value(7, Some(1.1)), Some(0.5));
        assert_eq!(a.value(7, Some(2.0)), Some(1.0));
        assert!(!a.push(8, 1200, 1.0));
        assert_eq!(a.value(8, Some(1.1)), None);
    }

    #[test]
    fn stationary_samples_prevent_movement_spreading_over_a_long_pause() {
        let mut a = Animations::new([7].into_iter().collect());
        a.push(7, 1000, 0.0);
        a.push(7, 5000, 0.0);
        a.push(7, 5100, 1.0);
        assert_eq!(a.value(7, Some(4.9)), Some(0.0));
        assert!((a.value(7, Some(5.05)).unwrap() - 0.5).abs() < 1e-5);
        assert!(!a.push(7, 5050, 0.8));
        assert!(!a.push(7, 5100, 0.8));
        assert!(!a.push(7, 5200, f32::NAN));
        assert_eq!(a.value(7, Some(5.2)), Some(1.0));
        a.clear();
        assert_eq!(a.value(7, Some(5.2)), None);
        assert!(a.push(7, 100, 0.2));
    }

    /// A wheel turned twice round and back at a turn a second, its script's angle kept within
    /// 0..360 or -180..180 degrees: drawn, it never goes more than it was turned.
    #[test]
    fn a_wheel_whose_angle_starts_over_each_turn_is_drawn_going_on() {
        let turned = |t: f64| 720.0 * (t * 0.5).sin();
        let apart = |a: f64, b: f64| ((a - b + 540.0).rem_euclid(360.0) - 180.0).abs();
        let quick = 1.0 / 60.0;
        for (every, least, start) in [(quick, 0.0, 0.8), (0.1, 0.0, 0.0), (quick, -180.0, 0.35)] {
            let mut a = Animations::new([7].into_iter().collect());
            a.turns.insert(7, 360.0);
            for k in 1..38 {
                let t = start + k as f64 * every;
                let angle = (turned(t) - least).rem_euclid(360.0) + least;
                a.push(7, (t * 1000.0).round() as u32, angle as f32);
            }
            let (from, to) = (start + every, start + every * 37.0);
            for k in 0..500 {
                let t = from + (to - from) * k as f64 / 500.0;
                let drawn = a.value(7, Some(t)).unwrap() as f64;
                assert!(
                    apart(drawn, turned(t)) < 1.5,
                    "{every} {least} {t}: {drawn}"
                );
            }
        }
    }

    #[test]
    fn a_needle_that_jumps_and_a_wheel_that_is_no_angle_go_their_own_way() {
        let mut a = Animations::new([7, 8].into_iter().collect());
        a.turns.insert(7, 360.0);
        for (id, to) in [(7, 300.0), (8, 360.0)] {
            a.push(id, 1000, 0.0);
            a.push(id, 1016, to);
            assert!((a.value(id, Some(1.008)).unwrap() - to / 2.0).abs() < 0.1);
            assert_eq!(a.value(id, Some(1.016)), Some(to));
        }
    }

    #[test]
    fn only_what_does_nothing_but_turn_has_a_whole_turn() {
        use omsi_model::AnimKind::{Rot, Trans};
        let mut program = Program::default();
        let ids = ["wheel", "radians", "door", "mixed", "still"].map(|n| program.declare_var(n));
        let animation = |(variable, kind, factor): (&str, _, f32)| omsi_model::Animation {
            variable: variable.into(),
            kind: Some(kind),
            factor,
            ..Default::default()
        };
        let all = [
            ("Wheel", Rot, 1.0),
            (" wheel", Rot, -1.0),
            ("radians", Rot, 57.29578),
            ("door", Trans, 1.0),
            ("mixed", Rot, 1.0),
            ("mixed", Rot, 2.0),
            ("mixed", Rot, 1.0),
            ("still", Rot, 0.0),
            ("1", Rot, 1.0),
        ];
        let model = omsi_model::Model {
            meshes: vec![omsi_model::MeshDef {
                animations: all.into_iter().map(animation).collect(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let turns = whole_turns(&program, [&model].into_iter());
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[&ids[0]], 360.0);
        assert!((turns[&ids[1]] - std::f32::consts::TAU).abs() < 1e-4);
    }

    #[test]
    fn model_references_include_all_meshes_and_trailers_without_duplicates() {
        let mut program = Program::default();
        let door = program.declare_var("door");
        let cockpit = program.declare_var("switch");
        let rear = program.declare_var("rear");
        let model = |names: &[&str]| omsi_model::Model {
            meshes: vec![omsi_model::MeshDef {
                animations: names
                    .iter()
                    .map(|name| omsi_model::Animation {
                        variable: name.to_string(),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let front = model(&[" door ", "switch", "DOOR", "1", "missing"]);
        let trailer = model(&["rear"]);
        assert_eq!(
            model_variables(&program, [&front, &trailer].into_iter()),
            [door, cockpit, rear].into_iter().collect()
        );
    }
}
