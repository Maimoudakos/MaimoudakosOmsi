//! Another player at the wheel of our bus: what they do with the wheel, the pedals and the
//! switches comes to the bus's owner, whose game alone drives the bus; what became of it goes
//! back with the bus's state, more often than the session's other players get it. The host
//! passes both on and reads neither.
//!
//! ```text
//! 0      MAGIC (0xBF)
//! 1      PROTOCOL
//! 2      kind: 0 the driver's input, 1 the owner's answer, 2 the bus's moving parts
//! 3      0
//! 4..8   who sends it, 8..12 whom it is for (player ids, u32 LE)
//! 12..16 the lending's number: one that has ended is not listened to
//! input:  16..20 its number, 20..24 the driver's clock (ms), 24..32 steering (i16), throttle,
//!         brake, clutch (u16), 32..36 the first switch's number, 36 how many,
//!         then for each: 1 pressed or 0 let go, its name's length, its name
//! answer: 16..20 the last input taken, 20..24 its clock, 24..28 the last switch worked,
//!         28.. the bus's state (`wire::encode_state`), or nothing
//! parts:  16..20 the owner's clock (ms), 20..24 the variable table's hash, 24 all that moved
//!         is in it (1) or not (0), 25 how many, then for each: its number in the table (u16),
//!         its value (f32)
//! ```
//!
//! The pedals and the wheel are places, not movements, so the newest datagram is all there is
//! to know and none is sent again. A switch must be worked once each and in order: every input
//! repeats those the owner has not confirmed, so a lost one costs a frame and not a time-out.
//!
//! The moving parts (`Parts`) are for the driver alone: the session's others get every part ten
//! times a second or less and draw them two of those behind, which a passenger does not mind and
//! whoever turns the wheel does. Only what moved goes out, so that they can come as often as the
//! bus itself.

use super::*;
use std::collections::VecDeque;

pub const MAGIC: u8 = 0xBF;
/// Inputs, and answers, a second.
pub const RATE: f32 = 60.0;
/// (a player who drives another's bus while their own is driven sends the input, the answer
/// and the parts, each `RATE` times; with room for a link that stalled and delivers at once)
pub(crate) const CONTROL_RATE: (f32, f32) = (4.0 * RATE, 5.0 * RATE);
const HEAD: usize = 16;
const DRIVE_HEAD: usize = 37;
const REPLY_HEAD: usize = 28;
const PARTS_HEAD: usize = 26;
/// The most parts of one datagram (it stays as short as the longest input).
pub const MAX_PARTS: usize = (MAX_DRIVE - PARTS_HEAD) / 6;
/// What moved is said this many times: any but the last may be lost.
const SAID: u8 = 9;
/// The longest name of a switch.
pub const MAX_NAME: usize = 80;
/// The longest input: with the encryption it stays inside one packet everywhere.
const MAX_DRIVE: usize = 1000;
/// Switches waiting to be confirmed; past that the link is as good as gone.
pub const MAX_WAITING: usize = 64;
/// Datagrams waiting for the game.
const QUEUE: usize = 128;

/// Where the wheel (-1 left ... 1 right) and the pedals (0 ... 1) are.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Axes {
    pub steering: f32,
    pub throttle: f32,
    pub brake: f32,
    pub clutch: f32,
}

/// A switch pressed (`down`) or let go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub down: bool,
    pub name: String,
}

/// The driver's input as it travels.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drive {
    pub seq: u32,
    pub sent_ms: u32,
    pub axes: Axes,
    /// The number of `events[0]`.
    pub first: u32,
    pub events: Vec<Event>,
}

/// The owner's answer: the last input taken, the driver's clock in it, the last switch worked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Reply {
    pub applied: u32,
    pub echo_ms: u32,
    pub events: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    Drive(Drive),
    Reply(Reply),
}

/// A datagram for this game.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlIn {
    pub from: u32,
    pub epoch: u32,
    pub body: Body,
}

/// Is `a` newer than `b` (they wrap around)?
pub fn newer(a: u32, b: u32) -> bool {
    a != b && a.wrapping_sub(b) < 0x8000_0000
}

fn head(out: &mut Vec<u8>, kind: u8, from: u32, to: u32, epoch: u32) {
    out.clear();
    out.extend([MAGIC, PROTOCOL as u8, kind, 0]);
    for v in [from, to, epoch] {
        out.extend(v.to_le_bytes());
    }
}

fn unit(v: f32) -> u16 {
    // (a NaN becomes 0: a pedal let go)
    (v.clamp(0.0, 1.0) * 65535.0).round() as u16
}

/// The input, into `out` (kept between frames, so that nothing is allocated for it).
pub fn encode_drive(out: &mut Vec<u8>, from: u32, to: u32, epoch: u32, input: &Input) {
    head(out, 0, from, to, epoch);
    out.extend(input.seq.to_le_bytes());
    out.extend(input.sent_ms.to_le_bytes());
    let a = input.axes;
    out.extend(((a.steering.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    for v in [a.throttle, a.brake, a.clutch] {
        out.extend(unit(v).to_le_bytes());
    }
    out.extend(input.outbox.first.to_le_bytes());
    let count = out.len();
    out.push(0);
    for e in &input.outbox.waiting {
        if out.len() + 2 + e.name.len() > MAX_DRIVE {
            break;
        }
        out.extend([e.down as u8, e.name.len() as u8]);
        out.extend(e.name.as_bytes());
        out[count] += 1;
    }
}

pub fn encode_reply(out: &mut Vec<u8>, from: u32, to: u32, epoch: u32, r: &Reply, state: &[u8]) {
    head(out, 1, from, to, epoch);
    for v in [r.applied, r.echo_ms, r.events] {
        out.extend(v.to_le_bytes());
    }
    out.extend(state);
}

/// Who sends it and whom it is for: what the host reads of it.
fn route(data: &[u8], proto: u8) -> Option<(u32, u32)> {
    if data.len() < HEAD || data[0] != MAGIC || data[1] != proto || data[2] > 2 || data[3] != 0 {
        return None;
    }
    let (from, to) = (long(data, 4)?, long(data, 8)?);
    (from != 0 && to != 0 && from != to).then_some((from, to))
}

fn long(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn short(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

/// The datagram taken apart (with the bus's state behind an answer), or None for one that does
/// not hold together.
pub fn decode(data: &[u8], proto: u8) -> Option<(ControlIn, &[u8])> {
    let (from, _) = route(data, proto).filter(|_| data[2] < 2)?;
    let epoch = long(data, 12)?;
    if data[2] == 1 {
        let reply = Reply {
            applied: long(data, 16)?,
            echo_ms: long(data, 20)?,
            events: long(data, 24)?,
        };
        let body = Body::Reply(reply);
        return Some((ControlIn { from, epoch, body }, data.get(REPLY_HEAD..)?));
    }
    let pedal = |at| Some(short(data, at)? as f32 / 65535.0);
    let mut drive = Drive {
        seq: long(data, 16)?,
        sent_ms: long(data, 20)?,
        axes: Axes {
            steering: (short(data, 24)? as i16 as f32 / 32767.0).max(-1.0),
            throttle: pedal(26)?,
            brake: pedal(28)?,
            clutch: pedal(30)?,
        },
        first: long(data, 32)?,
        events: Vec::new(),
    };
    let count = *data.get(36)? as usize;
    let mut rest = data.get(DRIVE_HEAD..)?;
    if count > MAX_WAITING {
        return None;
    }
    for _ in 0..count {
        let (&[down, len], tail) = rest.split_first_chunk::<2>()?;
        let (name, tail) = tail.split_at_checked(len as usize)?;
        let name = std::str::from_utf8(name).ok().filter(|n| named(n))?;
        if down > 1 {
            return None;
        }
        drive.events.push(Event {
            down: down == 1,
            name: name.to_string(),
        });
        rest = tail;
    }
    let body = Body::Drive(drive);
    rest.is_empty()
        .then_some((ControlIn { from, epoch, body }, rest))
}

/// Where the moving parts of the bus were at one moment of its owner's clock.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Parts {
    pub from: u32,
    pub sent_ms: u32,
    pub table: u32,
    /// What is not in it has not moved.
    pub whole: bool,
    pub values: Vec<(u16, f32)>,
}

fn decode_parts(data: &[u8], proto: u8) -> Option<Parts> {
    let (from, _) = route(data, proto).filter(|_| data[2] == 2)?;
    let count = *data.get(25)? as usize;
    let body = data.get(PARTS_HEAD..)?;
    if data[24] > 1 || body.len() != count * 6 {
        return None;
    }
    let values = body.chunks_exact(6).map(|d| {
        let value = f32::from_le_bytes([d[2], d[3], d[4], d[5]]);
        (u16::from_le_bytes([d[0], d[1]]), value)
    });
    Some(Parts {
        from,
        sent_ms: long(data, 16).filter(|ms| *ms != 0)?,
        table: long(data, 20)?,
        whole: data[24] == 1,
        values: values.collect(),
    })
}

/// Which parts go out: those that moved, and for a moment after (`SAID`).
#[derive(Default)]
struct Moving {
    /// The lending and the table this is about.
    of: (u32, u32),
    due: f32,
    said: Vec<f32>,
    left: Vec<u8>,
    /// Where the next datagram begins when one does not hold them all.
    next: usize,
    out: Vec<(u16, f32)>,
}

impl Moving {
    /// The parts to send now (`out`), and whether they are all that moved. None: not yet.
    fn tick(&mut self, of: (u32, u32), values: &[(u16, f32)], dt: f32) -> Option<bool> {
        if self.of != of || self.said.len() != values.len() {
            *self = Moving {
                of,
                due: 1.0 / RATE,
                said: vec![f32::NAN; values.len()],
                left: vec![0; values.len()],
                ..Default::default()
            };
        }
        self.due += dt;
        if self.due + 1.0e-3 < 1.0 / RATE {
            return None;
        }
        self.due = (self.due - 1.0 / RATE).clamp(0.0, 1.0 / RATE);
        for ((_, v), (said, left)) in values.iter().zip(self.said.iter_mut().zip(&mut self.left)) {
            if v.is_finite() && v.to_bits() != said.to_bits() {
                (*said, *left) = (*v, SAID);
            }
        }
        self.out.clear();
        let n = values.len();
        let moving = self.left.iter().filter(|l| **l > 0).count();
        let from = if moving > MAX_PARTS { self.next } else { 0 };
        for i in (0..n).map(|k| (from + k) % n) {
            if self.left[i] == 0 {
                continue;
            }
            if self.out.len() == MAX_PARTS {
                self.next = i;
                break;
            }
            self.left[i] -= 1;
            self.out.push((values[i].0, self.said[i]));
        }
        Some(moving <= MAX_PARTS)
    }
}

fn named(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME && !name.chars().any(char::is_control)
}

/// The switches the driver worked and the owner has not confirmed, oldest first.
#[derive(Debug, Clone)]
pub struct Outbox {
    first: u32,
    waiting: VecDeque<Event>,
}

impl Default for Outbox {
    fn default() -> Self {
        Outbox {
            first: 1,
            waiting: VecDeque::new(),
        }
    }
}

impl Outbox {
    /// False: the name does not travel, or too many wait (the link is as good as gone).
    pub fn push(&mut self, name: &str, down: bool) -> bool {
        if !named(name) || self.waiting.len() >= MAX_WAITING {
            return false;
        }
        self.waiting.push_back(Event {
            down,
            name: name.to_string(),
        });
        true
    }

    /// The owner has worked all up to number `last`.
    pub fn confirm(&mut self, last: u32) {
        while !self.waiting.is_empty() && !newer(self.first, last) {
            self.waiting.pop_front();
            self.first = self.first.wrapping_add(1);
        }
    }

    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }
}

/// The driver's side: what goes with the next datagram.
#[derive(Debug, Clone, Default)]
pub struct Input {
    pub seq: u32,
    pub sent_ms: u32,
    pub axes: Axes,
    pub outbox: Outbox,
}

/// The owner's side: the newest input, and each switch once and in order.
#[derive(Debug, Clone, Default)]
pub struct Inbox {
    reply: Reply,
    axes: Axes,
}

impl Inbox {
    /// An input came. The switches in it that are new, or None when it is an old one.
    pub fn take(&mut self, drive: Drive) -> Option<impl Iterator<Item = Event> + use<>> {
        if !newer(drive.seq, self.reply.applied) {
            return None;
        }
        self.axes = drive.axes;
        self.reply.applied = drive.seq;
        self.reply.echo_ms = drive.sent_ms;
        // (a gap cannot come from our own `Outbox`: nothing is taken then, nor confirmed)
        let known = self.reply.events.wrapping_add(1).wrapping_sub(drive.first) as usize;
        let known = known.min(drive.events.len());
        let new = (drive.events.len() - known) as u32;
        self.reply.events = self.reply.events.wrapping_add(new);
        Some(drive.events.into_iter().skip(known))
    }

    pub fn axes(&self) -> Axes {
        self.axes
    }

    /// What the owner answers now.
    pub fn reply(&self) -> Reply {
        self.reply
    }
}

/// When the state of a driven bus is due: once for each step of the simulation that moved it,
/// `RATE` a second. Sent by the clock alone, at more frames a second than steps, one step went
/// twice and another not at all.
#[derive(Default)]
pub struct Pace {
    since: f32,
    /// The moment of the last one sent.
    stamp: u32,
}

impl Pace {
    /// A frame of `dt` seconds, the bus being where it was at `stamp`.
    pub fn due(&mut self, dt: f32, stamp: u32) -> bool {
        self.since += dt;
        // (the same step's moment comes out a millisecond apart from frame to frame; a bus
        // that stands still in a pause is told of as well)
        let moved = stamp.abs_diff(self.stamp) > 2 && self.since > 0.4 / RATE;
        let due = moved || self.since > 2.0 / RATE;
        if due {
            (self.since, self.stamp) = (0.0, stamp);
        }
        due
    }
}

/// What the session sends of all this by itself, once told.
#[derive(Default)]
pub(crate) struct Sending {
    pace: Pace,
    seq: u16,
    /// The driver of our bus, the lending's number, and the answer to them.
    driver: Option<(u32, u32, Reply)>,
    /// (used again for each datagram)
    out: Vec<u8>,
    pub(super) incoming: Vec<ControlIn>,
    moving: Moving,
    parts: Vec<Parts>,
}

impl LanSession {
    /// Player `to` drives our bus: they get its state with our answer, `RATE` times a second
    /// (None: nobody does). Told every frame, before `tick`.
    pub fn answer_driver(&mut self, driver: Option<(u32, u32, Reply)>) {
        self.control.driver = driver;
    }

    /// Our input for the bus of player `to`. The caller keeps to `RATE`.
    pub fn send_drive(&mut self, to: u32, epoch: u32, input: &mut Input) {
        input.seq = input.seq.wrapping_add(1);
        input.sent_ms = self.stamp_ms();
        let mut out = std::mem::take(&mut self.control.out);
        encode_drive(&mut out, self.my_id, to, epoch, input);
        self.send_control(&out, to);
        self.control.out = out;
    }

    /// What came for this game since the last call, oldest first.
    pub fn take_control(&mut self) -> Vec<ControlIn> {
        std::mem::take(&mut self.control.incoming)
    }

    /// Somebody drives our bus: `send_parts` has whom to send them to.
    pub fn is_driven(&self) -> bool {
        self.control.driver.is_some()
    }

    /// Where the moving parts of our bus are this frame (their numbers in the variable table
    /// `table`, always the same ones), for the one who drives it.
    pub fn send_parts(&mut self, table: u32, values: &[(u16, f32)], dt: f32) {
        let Some((to, epoch, _)) = self.control.driver.filter(|_| self.connected) else {
            return;
        };
        let Some(whole) = self.control.moving.tick((epoch, table), values, dt) else {
            return;
        };
        let mut out = std::mem::take(&mut self.control.out);
        head(&mut out, 2, self.my_id, to, epoch);
        out.extend(self.own_stamp_ms().to_le_bytes());
        out.extend(table.to_le_bytes());
        out.extend([whole as u8, self.control.moving.out.len() as u8]);
        for (index, value) in &self.control.moving.out {
            out.extend(index.to_le_bytes());
            out.extend(value.to_le_bytes());
        }
        self.send_control(&out, to);
        self.control.out = out;
    }

    /// The moving parts of the bus we drive that came since the last call, oldest first.
    pub fn take_parts(&mut self) -> Vec<Parts> {
        std::mem::take(&mut self.control.parts)
    }

    fn send_control(&self, data: &[u8], to: u32) {
        let way = match self.role {
            Role::Host => self.peers.get(&to).and_then(|p| p.addr),
            Role::Client => self.host.filter(|_| self.connected),
        };
        if let Some(way) = way {
            self.send(data, way);
        }
    }

    /// The state of our bus for the one who drives it, stamped as `send_own` stamps it.
    pub(super) fn control_tick(&mut self, dt: f32, mine: &Pose) {
        let Some((to, epoch, reply)) = self.control.driver else {
            self.control.pace = Pace::default();
            return;
        };
        let stamp = self.own_stamp_ms();
        if !self.control.pace.due(dt, stamp) {
            return;
        }
        let mut p = mine.clone();
        p.id = self.my_id;
        p.sent_ms = stamp;
        // (numbered apart: the host thins the ordinary ones out by their numbers)
        self.control.seq = self.control.seq.wrapping_add(1);
        let state = wire::encode_state(&p, PROTOCOL as u8, self.control.seq);
        let mut out = std::mem::take(&mut self.control.out);
        encode_reply(&mut out, self.my_id, to, epoch, &reply, &state);
        self.send_control(&out, to);
        self.control.out = out;
    }

    pub(super) fn on_control(&mut self, data: &[u8], from: SocketAddr) {
        let Some((sender, to)) = route(data, PROTOCOL as u8) else {
            return;
        };
        if self.role == Role::Host {
            if self
                .checked_peer(sender, from, CONTROL_RATE, PeerTraffic::Control)
                .is_none()
            {
                return;
            }
            if to != self.my_id {
                self.pass(data, to);
                return;
            }
        }
        if to != self.my_id || sender == self.my_id {
            return;
        }
        if data[2] == 2 {
            let parts = decode_parts(data, PROTOCOL as u8);
            if let Some(parts) = parts.filter(|_| self.control.parts.len() < QUEUE) {
                self.control.parts.push(parts);
            }
            return;
        }
        let Some((packet, state)) = decode(data, PROTOCOL as u8) else {
            return;
        };
        if let Some((id, seq, state)) = wire::decode_state(state, PROTOCOL as u8) {
            if let Some(peer) = self.peers.get_mut(&id).filter(|_| id == sender) {
                peer.take_driven_state(seq, state);
            }
        }
        if self.control.incoming.len() < QUEUE {
            self.control.incoming.push(packet);
        }
    }
}

#[cfg(test)]
#[path = "control_tests.rs"]
mod tests;
