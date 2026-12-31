//! Two players and one bus on the game's side: whose wheel, pedals and switches work the bus a
//! player owns ([`Wheel`]), and what the session has to be told of it each frame
//! ([`SharedWheel`]). `control` has the agreement between the two games.

use crate::control::{Borrowing, Lending, News, Told, Word};
use omsi_net::LanSession;
use omsi_net::control::{Axes, Body, MAX_NAME};

/// A bus nobody has a foot on is braked over this long (s).
const BRAKING: f32 = 1.5;
/// A pedal below this is let go.
const AT_REST: f32 = 0.05;

/// What a driver does in the game and not in the bus's script, as it goes to the owner's game.
pub const SERVICE: &str = "@service";
pub const GEAR_UP: &str = "@gear_up";
pub const GEAR_DOWN: &str = "@gear_down";
pub const SALOON: &str = "@saloon";
pub const FLASH: &str = "@flash";

/// The movement of a held switch goes out this often (s): the owner confirms each message.
const DRAG_EVERY: f32 = 1.0 / 30.0;
/// The farthest one message moves a switch (pixels).
const DRAG_FAR: f32 = 500.0;

/// What the mouse does to the bus's switches (`[mouseevent]`), as it goes to the owner's game.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hand<'a> {
    /// The switch with this event is pressed, or let go: in a coupled part (its number) or the
    /// bus itself.
    Hold(Option<usize>, &'a str),
    /// The mouse moved with the switch held (pixels).
    Drag(f32, f32),
    /// The mouse wheel turned a switch of the bus by this much.
    Notch(f32, &'a str),
    /// The hand is off the switch and leaves it pressed.
    Keep,
}

impl<'a> Hand<'a> {
    fn name(self) -> String {
        match self {
            Hand::Hold(part, event) => format!("@m{} {event}", part.map_or(0, |k| k + 1)),
            Hand::Drag(x, y) => format!("@d{x:.1} {y:.1}"),
            Hand::Notch(by, event) => format!("@n{by:.1} {event}"),
            Hand::Keep => "@k".into(),
        }
    }

    pub fn parse(name: &'a str) -> Option<Hand<'a>> {
        let moved = |s: &str| {
            let v = s.parse::<f32>().ok().filter(|v| v.is_finite())?;
            Some(v.clamp(-DRAG_FAR, DRAG_FAR))
        };
        if name == "@k" {
            return Some(Hand::Keep);
        }
        let (what, rest) = name.strip_prefix('@')?.split_at_checked(1)?;
        let (first, second) = rest.split_once(' ')?;
        match what {
            "m" => Some(Hand::Hold(
                first.parse::<usize>().ok()?.checked_sub(1),
                second,
            )),
            "d" => Some(Hand::Drag(moved(first)?, moved(second)?)),
            "n" => Some(Hand::Notch(moved(first)?, second)),
            _ => None,
        }
    }
}

/// Who works this bus, when it is not simply its own player.
#[derive(Default)]
pub struct Wheel {
    /// Another player's wheel and pedals: these drive the bus, and of the own player's the
    /// brake alone counts.
    pub afar: Option<Axes>,
    lent: Option<Away>,
    hold: Option<Hold>,
    /// The switch another player holds with their mouse, and its movement not yet done here.
    pub hand: Option<(f32, f32)>,
}

/// This player at the wheel of another's bus.
#[derive(Default)]
pub struct Away {
    /// That bus's speed (km/h) and tightest curvature, which the keys' steering goes by.
    kmh: f32,
    lock: f32,
    axes: Axes,
    /// The switches worked since they were last taken, and those held down.
    out: Vec<(String, bool)>,
    held: Vec<String>,
    /// The switch the mouse holds, its movement not yet sent, and since when.
    mouse: Option<(String, (f32, f32), f32)>,
}

/// The bus come back to its own player: braked until they press a pedal that was let go.
struct Hold {
    brake: f32,
    /// The throttle and the brake have been let go since.
    rested: [bool; 2],
}

impl Away {
    fn work(&mut self, name: &str, down: bool) {
        let at = self.held.iter().position(|h| h.eq_ignore_ascii_case(name));
        match (down, at) {
            (true, None) => self.held.push(name.to_string()),
            // (pressed before we took that wheel: it was this bus's)
            (false, None) => return,
            (false, Some(k)) => drop(self.held.swap_remove(k)),
            (true, Some(_)) => {}
        }
        self.out.push((name.to_string(), down));
    }

    fn say(&mut self, hand: Hand) {
        // (let go at once: nothing is left held by it)
        self.out.push((hand.name(), false));
    }

    fn send_moved(&mut self) {
        if let Some((_, moved, since)) = self.mouse.as_mut() {
            let (x, y) = std::mem::take(moved);
            *since = 0.0;
            if (x, y) != (0.0, 0.0) {
                self.say(Hand::Drag(x, y));
            }
        }
    }
}

impl Wheel {
    /// This player drives another's bus.
    pub fn away(&self) -> bool {
        self.lent.is_some()
    }

    /// The switch goes to the bus driven when that is another player's. False: it is ours.
    pub fn sent(&mut self, name: &str, down: bool) -> bool {
        match self.lent.as_mut() {
            Some(l) => l.work(name, down),
            None => return false,
        }
        true
    }

    /// The same for one pressed and let go at once.
    pub fn sent_tap(&mut self, name: &str) -> bool {
        self.sent(name, true) && self.sent(name, false)
    }

    /// The mouse presses a switch of the bus driven. False: it cannot be told there.
    pub fn grab(&mut self, part: Option<usize>, event: &str) -> bool {
        self.let_go(false);
        let name = Hand::Hold(part, event).name();
        let Some(l) = self.lent.as_mut().filter(|_| name.len() <= MAX_NAME) else {
            return false;
        };
        l.work(&name, true);
        l.mouse = Some((name, (0.0, 0.0), 0.0));
        true
    }

    /// The mouse moved with that switch held. False: this player drives their own bus.
    pub fn drag(&mut self, dx: f32, dy: f32) -> bool {
        if let Some((_, moved, _)) = self.lent.as_mut().and_then(|l| l.mouse.as_mut()) {
            *moved = (moved.0 + dx, moved.1 + dy);
        }
        self.away()
    }

    /// The mouse lets that switch go; `keep`: and leaves it pressed.
    pub fn let_go(&mut self, keep: bool) {
        let Some(l) = self.lent.as_mut() else { return };
        l.send_moved();
        let Some((name, ..)) = l.mouse.take() else {
            return;
        };
        if keep {
            l.held.retain(|h| *h != name);
            l.say(Hand::Keep);
        } else {
            l.work(&name, false);
        }
    }

    /// A notch of the mouse wheel over a switch of the bus driven.
    pub fn notch(&mut self, by: f32, event: &str) {
        let hand = Hand::Notch(by, event);
        if let Some(l) = self.lent.as_mut().filter(|_| hand.name().len() <= MAX_NAME) {
            l.say(hand);
        }
    }

    /// Take the wheel of another's bus, at this speed and with this tightest curvature (each
    /// frame). The caller lets go of this bus's keys first.
    pub fn drive_other(&mut self, kmh: f32, lock: f32) {
        let l = self.lent.get_or_insert_with(Default::default);
        (l.kmh, l.lock) = (kmh, lock);
    }

    /// Back at the own wheel.
    pub fn drive_own(&mut self) {
        if self.lent.take().is_some() {
            self.hold(1.0);
        }
    }

    /// Where the wheel and the pedals are for the bus driven, and the switches worked.
    pub fn take_sent(&mut self) -> (Axes, Vec<(String, bool)>) {
        let l = self.lent.as_mut();
        l.map_or_else(Default::default, |l| (l.axes, std::mem::take(&mut l.out)))
    }

    /// What drives the bus from afar this frame; the own player gets it back braked.
    pub fn set_afar(&mut self, axes: Option<Axes>) {
        if let (Some(was), None) = (self.afar, axes) {
            self.hold(was.brake);
        }
        self.afar = axes;
    }

    fn hold(&mut self, brake: f32) {
        self.hold = Some(Hold {
            brake,
            rested: [false; 2],
        });
    }

    /// The other bus out of this player's hands for a moment (None), and back.
    pub fn aside(&mut self, lent: Option<Away>) -> Option<Away> {
        std::mem::replace(&mut self.lent, lent)
    }

    /// The speed and the curvature the steering keys go by.
    pub fn steers(&self) -> Option<(f32, f32)> {
        self.lent.as_ref().map(|l| (l.kmh, l.lock))
    }

    /// The pedals that work this bus, of its player's (`own`, the clutch and the wheel in it
    /// for the bus they may drive instead).
    pub fn pedals(&mut self, dt: f32, own: Axes) -> (f32, f32) {
        if let Some(l) = self.lent.as_mut() {
            l.axes = own;
            if let Some((_, _, since)) = l.mouse.as_mut() {
                *since += dt;
                if *since >= DRAG_EVERY {
                    l.send_moved();
                }
            }
            return (0.0, 1.0);
        }
        if let Some(a) = self.afar {
            return (a.throttle, a.brake.max(own.brake));
        }
        if let Some(h) = self.hold.as_mut() {
            let mut pressed = false;
            for (v, rested) in [own.throttle, own.brake].into_iter().zip(&mut h.rested) {
                pressed |= *rested && v > AT_REST;
                *rested |= v <= AT_REST;
            }
            if !pressed {
                h.brake = (h.brake + dt / BRAKING).min(1.0);
                return (0.0, h.brake);
            }
            self.hold = None;
        }
        (own.throttle, own.brake)
    }

    /// The clutch and the steering that work this bus.
    pub fn rest(&self, clutch: f32, steering: f32) -> (f32, f32) {
        match self.afar {
            Some(a) => (a.clutch.max(clutch), a.steering),
            None => (clutch, steering),
        }
    }
}

/// Out of the bus we drive for this long (s), we have left its wheel.
const LEFT: f32 = 1.0;

/// What a frame of the game has for [`SharedWheel::step`].
pub struct Frame {
    /// Our bus, by a number of its own; None without one.
    pub bus: Option<u64>,
    /// The player in whose bus we are.
    pub aboard: Option<u32>,
    pub paused: bool,
}

/// What became of our bus, and of our driving another's.
pub type Both = (Option<News>, Option<News>);

/// Our wheel lent, and another's in our hands.
#[derive(Default)]
pub struct SharedWheel {
    pub lending: Lending,
    pub borrowing: Borrowing,
    /// Our bus as it was lent: another one is not theirs to drive.
    bus: Option<u64>,
    out_of_bus: f32,
}

fn say(lan: &mut LanSession, told: &Told) {
    for (to, line) in &told.say {
        lan.command(*to, line);
    }
}

impl SharedWheel {
    /// Offer the wheel of our bus `bus` to player `to`.
    pub fn offer(&mut self, to: u32, bus: Option<u64>) {
        if bus.is_some() && self.borrowing.owner().is_none() && self.lending.offer(to) {
            self.bus = bus;
        }
    }

    /// Our player's answer to the one who offers us theirs.
    pub fn answer(&mut self, lan: Option<&mut LanSession>, yes: bool) {
        let told = self.borrowing.answer(yes);
        if let Some(lan) = lan {
            say(lan, &told);
        }
    }

    /// A line of the handshake from player `from`.
    pub fn hear(&mut self, from: u32, word: Word, n: u32) -> Both {
        let ours = match word {
            Word::Yes | Word::No | Word::End => self.lending.hear(from, word, n),
            Word::Offer | Word::Go => None,
        };
        let theirs = match word {
            Word::Offer | Word::Go | Word::End => self.borrowing.hear(from, word, n),
            Word::Yes | Word::No => None,
        };
        if matches!(theirs, Some(News::Driving(_))) {
            self.out_of_bus = 0.0;
        }
        (ours, theirs)
    }

    /// Once a frame, after the session's own: the input for the bus driven sent or taken.
    /// `sent`: what our player did at the other's wheel (`Wheel::take_sent`).
    pub fn step(
        &mut self,
        lan: &mut LanSession,
        dt: f32,
        frame: &Frame,
        sent: (Axes, Vec<(String, bool)>),
    ) -> Both {
        for c in lan.take_control() {
            match c.body {
                Body::Drive(_) => self.lending.input(c),
                Body::Reply(_) => self.borrowing.reply(&c),
            }
        }
        let changed = self.lending.peer().is_some() && frame.bus != self.bus;
        let gone = if changed { self.lending.end() } else { None };
        let own = self.lending.step(dt);
        lan.answer_driver(self.lending.answer());
        let mut left = None;
        if let Some(owner) = self.borrowing.owner() {
            let away = frame.aboard != Some(owner);
            self.out_of_bus = if away { self.out_of_bus + dt } else { 0.0 };
            if self.out_of_bus > LEFT || frame.bus.is_none() {
                left = self.borrowing.end();
            }
        }
        let (mut axes, out) = sent;
        for (name, down) in &out {
            // (what cannot be sent leaves a switch as it is there: rather none of it)
            if self.borrowing.driving() && !self.borrowing.press(name, *down) {
                log::warn!("LAN: switch {name} does not reach the bus we drive: given back");
                left = self.borrowing.end();
            }
        }
        if frame.paused {
            // (our own game stands still: their bus does not)
            (axes.throttle, axes.brake) = (0.0, 0.5);
        }
        let (their, input) = self.borrowing.step(dt, axes);
        if let Some((to, n, input)) = input {
            lan.send_drive(to, n, input);
        }
        say(lan, &own);
        say(lan, &their);
        (gone.or(own.news), left.or(their.news))
    }

    /// The player list's lines about player `id` and a wheel: the text, and what it does.
    /// `aboard`: they are in our bus.
    pub fn lines(&self, id: u32, aboard: bool) -> Vec<(&'static str, &'static str)> {
        let (lent, driven) = (self.lending.peer(), self.borrowing.owner());
        let mut out = Vec::new();
        if lent == Some(id) {
            out.push(("Take the wheel of my bus back", "back"));
        } else if aboard && lent.is_none() && driven.is_none() {
            out.push(("Let them drive my bus", "lend"));
        }
        if self.borrowing.asked_by() == Some(id) {
            out.push(("Drive their bus", "drive"));
            out.push(("No thanks", "refuse"));
        } else if driven == Some(id) {
            out.push(("Give their bus back", "leave"));
        }
        out
    }
}

/// Whom the news is about and what the player is told, `{name}` being theirs. `ours`: it is
/// about our own bus.
pub fn notice(news: News, ours: bool) -> (u32, &'static str) {
    match news {
        News::Lent(id) => (id, "{name} drives your bus now. Your brake still works."),
        News::Asked(id) => (
            id,
            "{name} lets you drive their bus: answer in the player list (game menu)",
        ),
        News::Driving(id) => (id, "You drive the bus of {name} now"),
        News::Lost(id) => (id, "The connection to {name} is lost: the bus brakes"),
        News::Ended(id) if ours => (id, "Your bus is yours again: press a pedal to drive on"),
        News::Ended(id) => (id, "You no longer drive the bus of {name}"),
        News::Refused(id) => (id, "{name} does not want to drive your bus"),
    }
}

/// A number for a switch among the keys' scan codes, which are positive.
pub fn afar_key(name: &str) -> i32 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut h);
    h.finish() as i32 | i32::MIN
}

#[cfg(test)]
#[path = "shared_wheel_tests.rs"]
mod tests;
