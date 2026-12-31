//! Another player's bus as its driver sees it who sits in our game: both games' frames, the
//! owner's simulation in its fixed steps, and sixty states a second over a network. What is
//! drawn is compared frame by frame with a bus that goes evenly.
//!
//! Stamped with the frame's moment and drawn by the wall clock, the bus was 18 to 79 mm off
//! its share of a frame's way on average here, and up to 230 mm; now 2 to 5 mm, and up to 14.

use super::*;
use omsi_net::frame_clock::FrameClock;
use omsi_sim::tick::FixedStep;
use std::time::Duration;

struct Games {
    their_fps: f64,
    fps: f64,
    /// How much later than the frame's start its LAN stage runs, at worst (s): their's and ours.
    busy: f64,
    /// The way over the network (s), and how much longer at worst.
    takes: f64,
    late: f64,
}

/// The speed of the bus (m/s).
const SPEED: f64 = 14.0;

/// How uneven the bus goes: the mean and the worst difference of a frame's way from the
/// frame's share (mm).
#[derive(Debug)]
struct Shake {
    mean: f64,
    worst: f64,
}

fn aboard(g: &Games) -> Shake {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let seconds = 30.0;
    let mut clock = FrameClock::default();
    let mut step = FixedStep::new(omsi_sim::tick::RATE_HZ);
    let (mut pace, mut coming) = (omsi_net::control::Pace::default(), Vec::new());
    let dt = (1.0 / g.their_fps) as f32;
    for k in 0..(seconds * g.their_fps) as usize {
        let wall = k as f64 / g.their_fps + g.busy * random();
        step.advance(dt);
        let ms = clock.step(dt, wall * 1000.0);
        // (as `LanSession::own_stamp_ms` has it)
        let since = step.since_tick() as f64 * 1000.0;
        let sent_ms = (ms - since).round().max(1.0) as u32;
        if !pace.due(dt, sent_ms) {
            continue;
        }
        let pose = Pose {
            sent_ms,
            x: step.sim_time() * SPEED,
            speed_kmh: (SPEED * 3.6) as f32,
            heading: 90.0,
            ..Default::default()
        };
        coming.push((wall + g.takes + g.late * random(), pose));
    }
    coming.sort_by(|a, b| a.0.total_cmp(&b.0));
    let base = Instant::now();
    let mut track = PoseTrack::default();
    let mut clock = FrameClock::default();
    let (mut next, mut last) = (0, None::<f64>);
    let mut shake = Shake {
        mean: 0.0,
        worst: 0.0,
    };
    let (dt, mut n) = (1.0 / g.fps, 0);
    for k in 0..((seconds - 1.0) * g.fps) as usize {
        let wall = k as f64 / g.fps + g.busy * random();
        let at = base + Duration::from_secs_f64(wall);
        let ms = clock.step(dt as f32, wall * 1000.0);
        let mut history = std::collections::VecDeque::new();
        while next < coming.len() && coming[next].0 <= wall {
            history.push_back((at, coming[next].1.clone()));
            next += 1;
        }
        track.take_at(&history, wall, at);
        let Some(pose) = track.interpolated(ms / 1000.0) else {
            continue;
        };
        if let Some(before) = last.filter(|_| k as f64 * dt > 5.0) {
            let off = (pose.x - before - SPEED * dt).abs() * 1000.0;
            shake.mean += off;
            shake.worst = shake.worst.max(off);
            n += 1;
        }
        last = Some(pose.x);
    }
    shake.mean /= n as f64;
    shake
}

/// The frames a second there and here.
const FRAMES: [[f64; 2]; 7] = [
    [60.0, 60.0],
    [59.94, 60.0],
    [75.0, 60.0],
    [144.0, 60.0],
    [144.0, 144.0],
    [45.0, 60.0],
    [100.0, 75.0],
];

#[test]
fn a_bus_goes_evenly_under_its_driver_whatever_the_two_frame_rates() {
    // (one house, and over the internet)
    for (takes, late) in [(0.0005, 0.0005), (0.025, 0.008)] {
        for [their_fps, fps] in FRAMES {
            let shake = aboard(&Games {
                their_fps,
                fps,
                busy: 0.004,
                takes,
                late,
            });
            println!("{their_fps} to {fps}, {takes} s: {shake:.1?}");
            assert!(
                shake.mean < 8.0 && shake.worst < 22.0,
                "{their_fps} to {fps} frames, {takes} s: {shake:?}"
            );
        }
    }
}
