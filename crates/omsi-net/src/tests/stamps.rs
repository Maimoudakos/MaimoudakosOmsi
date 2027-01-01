//! The moments that the states of a bus are told under.

use super::*;

#[test]
fn a_state_is_stamped_with_the_moment_the_simulation_last_moved_the_bus() {
    let mut host = LanSession::host(0, "host", world("m"), true).unwrap();
    assert!(host.own_stamp_ms() >= 1);
    host.frame = frame_clock::FrameClock::at(5000.0);
    assert_eq!((host.stamp_ms(), host.own_stamp_ms()), (5000, 5000));
    host.set_behind(0.0124);
    assert_eq!((host.stamp_ms(), host.own_stamp_ms()), (5000, 4988));
    // frames of 6.9 ms and ticks of 16.7: no tick, no new moment; the next one a tick on
    for (frame, behind, stamp) in [(5006.9, 0.0193, 4988), (5013.8, 0.0095, 5004)] {
        host.frame = frame_clock::FrameClock::at(frame);
        host.set_behind(behind);
        assert_eq!(host.own_stamp_ms(), stamp);
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], host.local_addr().unwrap().port()));
    let mut a = LanSession::join_addr(vec![addr], None, "a", world("m")).unwrap();
    let poses = [pose(100.0), pose(200.0)];
    pump(&mut [&mut host, &mut a], &poses, 150, |s| {
        find(s[1], 100.0).is_some()
    });
    // the ordinary states and the driver's come with it alike
    for driver in [None, Some((a.my_id, 5, control::Reply::default()))] {
        host.answer_driver(driver);
        host.set_behind(3.0);
        pump(&mut [&mut host, &mut a], &poses, 60, |_| false);
        let last = find(&a, 100.0).unwrap().history.back().unwrap().1.sent_ms;
        let apart = host.stamp_ms() as i64 - last as i64;
        assert!((2990..3400).contains(&apart), "{apart} ms");
        host.set_behind(0.0);
    }
}
