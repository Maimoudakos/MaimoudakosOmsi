use super::*;

fn away() -> Wheel {
    let mut w = Wheel::default();
    w.drive_other(0.0, 0.1);
    w
}

fn sent(w: &mut Wheel) -> Vec<(String, bool)> {
    w.take_sent().1
}

#[test]
fn what_the_mouse_does_reads_back_as_it_was_said() {
    for hand in [
        Hand::Hold(None, "cp_tuer 1"),
        Hand::Hold(Some(1), "rear_flap"),
        Hand::Drag(-12.5, 3.0),
        Hand::Notch(-40.0, "ignition"),
        Hand::Keep,
    ] {
        assert_eq!(Hand::parse(&hand.name()), Some(hand));
    }
    for bad in [
        "horn", "@", "@service", "@m", "@mx a", "@dnan 1", "@dinf 0", "@é a",
    ] {
        assert_eq!(Hand::parse(bad), None, "{bad}");
    }
    assert_eq!(Hand::parse("@d1e9 0"), Some(Hand::Drag(DRAG_FAR, 0.0)));
}

#[test]
fn a_dragged_switch_loses_no_movement_and_floods_nothing() {
    let mut w = away();
    assert!(w.grab(None, "knob"));
    // a second of dragging at 240 frames a second
    for _ in 0..240 {
        assert!(w.drag(1.0, 0.0));
        w.pedals(1.0 / 240.0, Axes::default());
    }
    w.drag(5.0, 0.0);
    w.let_go(false);
    let out = sent(&mut w);
    assert_eq!(out.first(), Some(&("@m0 knob".to_string(), true)));
    assert_eq!(out.last(), Some(&("@m0 knob".to_string(), false)));
    assert!(out.len() <= 34, "{} messages", out.len());
    let moved: f32 = (out.iter())
        .filter_map(|(n, _)| match Hand::parse(n) {
            Some(Hand::Drag(x, _)) => Some(x),
            _ => None,
        })
        .sum();
    assert_eq!(moved, 245.0);
    // held still, nothing is said
    w.grab(None, "knob");
    sent(&mut w);
    for _ in 0..60 {
        w.pedals(1.0 / 60.0, Axes::default());
    }
    assert!(sent(&mut w).is_empty());
}

#[test]
fn one_switch_at_a_time_is_held_and_one_that_cannot_be_named_is_left_alone() {
    let mut w = away();
    w.grab(None, "a");
    w.grab(Some(0), "b");
    let names: Vec<_> = sent(&mut w);
    let want = [("@m0 a", true), ("@m0 a", false), ("@m1 b", true)];
    assert_eq!(names, want.map(|(n, d)| (n.to_string(), d)));
    w.let_go(true);
    assert_eq!(sent(&mut w), [("@k".to_string(), false)]);
    w.let_go(false);
    assert!(!w.grab(None, &"x".repeat(MAX_NAME)));
    w.notch(1.0, &"x".repeat(MAX_NAME));
    assert!(sent(&mut w).is_empty());
    // at the own wheel the mouse is the own bus's
    let mut own = Wheel::default();
    assert!(!own.drag(1.0, 1.0) && !own.grab(None, "a"));
}
