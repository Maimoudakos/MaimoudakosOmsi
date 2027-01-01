//! The bus we steer over a network, as we see it from its seat: sixty states a second, and the
//! wheel with each. Compared frame by frame with what its owner's game did.

use super::playback::{FRAMES, LINKS, STALL};
use super::*;
use crate::animation_sync::Animations;
use std::time::Duration;

const WHEEL: omsi_script::VarId = 0;

/// Where the wheel is at `t` (s): small corrections about the middle, then quick ones left and
/// right.
fn wheel(t: f64) -> f64 {
    let quick = ((t * 0.5).sin() * 4.0).clamp(0.0, 1.0);
    0.06 * (4.0 * t).sin() + quick * 0.5 * (6.0 * t).sin()
}

/// What is seen of it.
#[derive(Debug, Default)]
struct Seen {
    /// Frames in which the bus is turned against the way it turned, and by how much (degrees).
    backwards: u32,
    back: f64,
    /// How often the wheel drawn changes its way, and how often its own did.
    turns: u32,
    own: u32,
}

fn steer(way: [f64; 4], frames: [f64; 2]) -> Seen {
    let [takes, late, lost, stalls] = way;
    let seconds = 40.0;
    // (a bus at 30 km/h, 6 m between its axles, 35 degrees of lock)
    let mut road = vec![[0.0f64; 3]];
    for ms in 0..(seconds * 1000.0) as usize + 1000 {
        let [x, y, heading] = *road.last().unwrap();
        let (v, lock) = (8.3, 35.0f64.to_radians());
        let turn = v / 6.0 * (wheel(ms as f64 / 1000.0) * lock).tan();
        let (sin, cos) = heading.to_radians().sin_cos();
        road.push([
            x + sin * v * 0.001,
            y + cos * v * 0.001,
            heading + turn.to_degrees() * 0.001,
        ]);
    }
    let at = |t: f64| road[((t * 1000.0).round().max(0.0) as usize).min(road.len() - 1)];
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let (ahead, mut stalled) = (100.0, 0.0f64);
    let mut coming: Vec<(f64, f64)> = (1..(seconds * 60.0) as usize)
        .map(|k| k as f64 / 60.0)
        .filter_map(|sent| {
            let (l, gone, stall) = (random(), random(), random());
            let comes = sent + ahead + takes;
            if stall < stalls / 3.0 {
                stalled = comes + STALL;
            }
            (gone >= lost).then_some(((comes + late * l).max(stalled), sent))
        })
        .collect();
    coming.sort_by(|a, b| a.0.total_cmp(&b.0));
    let base = Instant::now();
    let mut track = PoseTrack::default();
    let mut parts = Animations::new([WHEEL].into_iter().collect());
    let mut seen = Seen::default();
    let (mut next, mut now, frame) = (0, ahead, 1.0 / frames[1]);
    let mut last = None::<(f64, f64, f64)>;
    let mut ways = [0.0f64; 2];
    while now < ahead + seconds - 1.0 {
        now += frame;
        let here = base + Duration::from_secs_f64(now);
        let mut history = std::collections::VecDeque::new();
        while next < coming.len() && coming[next].0 <= now {
            let sent = coming[next].1;
            let [x, y, heading] = at(sent);
            let ms = (sent * 1000.0).round() as u32;
            history.push_back((
                here,
                Pose {
                    sent_ms: ms,
                    x,
                    y,
                    heading: heading as f32,
                    speed_kmh: 29.88,
                    ..Default::default()
                },
            ));
            parts.push(WHEEL, ms, wheel(sent) as f32);
            next += 1;
        }
        track.take_at(&history, now, here);
        let Some(pose) = track.interpolated_at(now) else {
            continue;
        };
        let t = track.animation_time.unwrap();
        let w = parts.value(WHEEL, Some(t)).unwrap() as f64;
        if now > ahead + 5.0 {
            if let Some((h0, w0, t0)) = last {
                let signed = |d: f64| (d + 540.0).rem_euclid(360.0) - 180.0;
                let step = signed(pose.heading as f64 - h0);
                let true_step = at(t)[2] - at(t0)[2];
                if step * true_step < 0.0 && step.abs() > 0.01 {
                    seen.backwards += 1;
                    seen.back = seen.back.max(step.abs());
                }
                let moved = [w - w0, wheel(t) - wheel(t0)];
                for ((way, step), turns) in
                    (ways.iter_mut().zip(moved)).zip([&mut seen.turns, &mut seen.own])
                {
                    if step.abs() > 1.0e-4 {
                        *turns += (step * *way < 0.0) as u32;
                        *way = step;
                    }
                }
            }
        }
        last = Some((pose.heading as f64, w, t));
    }
    seen
}

#[test]
fn the_wheel_and_the_bus_steered_from_afar_do_not_go_to_and_fro_by_themselves() {
    for (name, way) in &LINKS[..3] {
        for frames in FRAMES {
            let seen = steer(*way, frames);
            assert!(seen.own > 40, "{name}: it is steered");
            assert!(seen.turns <= seen.own + 2, "{name} {frames:?}: {seen:?}");
            assert!(
                seen.backwards <= 3 && seen.back < 0.05,
                "{name} {frames:?}: {seen:?}"
            );
        }
    }
}
