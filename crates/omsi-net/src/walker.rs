//! What the others are told of a player on foot.

/// A player on foot: where, facing where, how fast, and whether sitting in some bus.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Walker {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Where the body faces (degrees).
    pub heading: f32,
    pub speed: f32,
    /// Which way the walker goes (degrees): not where the body faces when stepping
    /// sideways or backwards (NaN from an older game: along `heading`).
    pub course: f32,
    pub seated: bool,
    /// Aboard a player's bus: that player's id, the place in its cabin (bus frame, m) and
    /// the seat taken (the others draw the walker in that bus, not at a world point that
    /// lags behind it).
    pub aboard: Option<Aboard>,
    /// Down on one knee, or bent low while walking.
    pub crouch: bool,
    /// How high they are off the ground in a jump (m; `z` has it in it).
    pub lift: f32,
}

/// The seat at the wheel (the last number the wire has room for: no passenger's).
pub const DRIVER_SEAT: u16 = 1023;

impl Walker {
    /// The player whose bus this one drives.
    pub fn at_wheel_of(&self) -> Option<u32> {
        let seat = |a: &Aboard| a.seat == Some(DRIVER_SEAT);
        self.aboard.filter(seat).map(|a| a.owner)
    }
}

/// Where a walker is in a player's bus.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Aboard {
    /// The bus's player (the host is 1).
    pub owner: u32,
    pub local: [f32; 3],
    pub seat: Option<u16>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seat_at_the_wheel_travels_and_is_no_passengers() {
        for (seat, owner) in [(Some(DRIVER_SEAT), Some(1)), (Some(40), None), (None, None)] {
            let mut pose = crate::tests::pose(5.0);
            pose.id = 2;
            pose.sent_ms = 9;
            pose.walker = Some(Walker {
                seated: seat.is_some(),
                aboard: Some(Aboard {
                    owner: 1,
                    local: [0.5, 4.0, 1.0],
                    seat,
                }),
                ..Default::default()
            });
            let data = crate::wire::encode_state(&pose, 3, 1);
            let walker = crate::wire::decode_state(&data, 3).unwrap().2.walker;
            assert_eq!(walker.unwrap().at_wheel_of(), owner);
        }
    }
}
