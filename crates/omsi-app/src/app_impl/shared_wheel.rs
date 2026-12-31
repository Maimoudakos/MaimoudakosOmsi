//! The wheel of our bus lent to another player, and theirs in our hands: what the session's
//! side of it (`omsi_lan::control`) asks of the game (`player::wheel` works the bus).

use super::*;
use crate::player::wheel;
use omsi_lan::control::{Borrowing, Lending, News, Told, Word};
use omsi_net::control::Body;
use omsi_ui::i18n::tr_fill;

/// Out of the bus we drive for this long (s), we have left its wheel.
const LEFT: f32 = 1.0;

/// What the game knows of both, for the session.
#[derive(Default)]
pub(crate) struct SharedWheel {
    pub(crate) lending: Lending,
    pub(crate) borrowing: Borrowing,
    /// Our bus as it was lent (`Player::uid`): another one is not theirs to drive.
    bus: Option<u64>,
    out_of_bus: f32,
}

impl App {
    /// A line of the handshake from player `from`.
    pub(crate) fn wheel_word(&mut self, from: u32, word: Word, n: u32) {
        let w = &mut self.net.wheel;
        let ours = match word {
            Word::Yes | Word::No | Word::End => w.lending.hear(from, word, n),
            Word::Offer | Word::Go => None,
        };
        let theirs = match word {
            Word::Offer | Word::Go | Word::End => w.borrowing.hear(from, word, n),
            Word::Yes | Word::No => None,
        };
        self.wheel_news(ours, theirs);
    }

    /// Once a frame, after the session's own: the input for the bus driven sent or taken.
    pub(crate) fn tick_wheel(&mut self, dt: f32) {
        let Some(lan) = self.net.lan.as_mut() else {
            return self.wheel_session_over();
        };
        let w = &mut self.net.wheel;
        for c in lan.take_control() {
            match c.body {
                Body::Drive(_) => w.lending.input(c),
                Body::Reply(_) => w.borrowing.reply(&c),
            }
        }
        // our bus
        let bus = self.player.as_ref().map(|p| p.uid);
        let gone = (w.lending.peer().is_some() && bus != w.bus).then(|| w.lending.end());
        let own = w.lending.step(dt);
        lan.answer_driver(w.lending.answer());
        // theirs
        let mut left = None;
        if let Some(owner) = w.borrowing.owner() {
            let aboard = (self.session.on_foot.as_ref())
                .and_then(|f| f.bus_aboard())
                .and_then(crate::humans::remote_bus_player);
            w.out_of_bus = if aboard == Some(owner) {
                0.0
            } else {
                w.out_of_bus + dt
            };
            if w.out_of_bus > LEFT || self.player.is_none() {
                left = w.borrowing.end();
            }
        }
        let (mut axes, out) = (self.player.as_mut())
            .map(|p| p.wheel.take_sent())
            .unwrap_or_default();
        for (name, down) in &out {
            // (what cannot be sent leaves a switch as it is there: rather none of it)
            if w.borrowing.driving() && !w.borrowing.press(name, *down) {
                log::warn!("LAN: switch {name} does not reach the bus we drive: given back");
                left = w.borrowing.end();
            }
        }
        if self.paused {
            // (our own game stands still: their bus does not)
            (axes.throttle, axes.brake) = (0.0, 0.5);
        }
        let (their, input) = w.borrowing.step(dt, axes);
        if let Some((to, n, input)) = input {
            lan.send_drive(to, n, input);
        }
        let say = |lan: &mut omsi_net::LanSession, told: &Told| {
            for (to, line) in &told.say {
                lan.command(*to, line);
            }
        };
        say(lan, &own);
        say(lan, &their);
        self.wheel_news(gone.flatten().or(own.news), left.or(their.news));
        self.work_shared_wheel();
    }

    /// The bus as it is driven from the next step on.
    fn work_shared_wheel(&mut self) {
        let w = &mut self.net.wheel;
        let owner = w.borrowing.owner();
        let (axes, events) = (w.lending.axes(), w.lending.take_events());
        let other = owner
            .and_then(|id| self.net.remotes.remotes.get(&id))
            .map(|rv| (rv.last.speed_kmh, rv.vehicle().ty.def.inv_min_turn_radius));
        if let Some(p) = self.player.as_mut() {
            match owner {
                Some(_) => {
                    let (kmh, lock) = other.unwrap_or_default();
                    p.wheel.drive_other(kmh, lock);
                }
                None => p.wheel.drive_own(),
            }
            p.wheel.set_afar(axes);
        }
        for e in events {
            self.work_afar(&e.name, e.down);
        }
    }

    /// A switch the driver of our bus worked.
    fn work_afar(&mut self, name: &str, down: bool) {
        match name {
            wheel::FLASH => {
                self.game_action_pressed("headlight_flash", down);
            }
            _ if name.starts_with('@') => match (name, down) {
                (wheel::SERVICE, true) => self.toggle_service(),
                (wheel::GEAR_UP, true) => drop(self.shift_gear(true)),
                (wheel::GEAR_DOWN, true) => drop(self.shift_gear(false)),
                (wheel::SALOON, true) => {
                    if let Some(p) = self.player.as_mut() {
                        p.toggle_saloon_lights();
                    }
                }
                _ => {}
            },
            _ => {
                if let Some(p) = self.player.as_mut() {
                    p.work_from_afar(name, down);
                }
            }
        }
    }

    /// The session is over: each has their own bus again.
    fn wheel_session_over(&mut self) {
        let w = &mut self.net.wheel;
        if w.lending.peer().is_none() && w.borrowing.owner().is_none() {
            return;
        }
        w.lending.end();
        w.borrowing.end();
        self.back_at_own_wheel();
        self.work_shared_wheel();
    }

    /// The keys held were the other bus's.
    fn back_at_own_wheel(&mut self) {
        self.release_vehicle_keys();
        if let Some(p) = self.player.as_mut() {
            p.wheel.drive_own();
        }
    }

    /// What became of our bus (`ours`) and of our driving another's (`theirs`).
    fn wheel_news(&mut self, ours: Option<News>, theirs: Option<News>) {
        for (news, own_bus) in [(ours, true), (theirs, false)] {
            let Some(news) = news else { continue };
            log::info!(
                "LAN: the wheel of {} bus: {news:?}",
                if own_bus { "our" } else { "their" }
            );
            let (id, text) = match (news, own_bus) {
                (News::Lent(id), _) => {
                    self.release_vehicle_keys();
                    self.input.autopilot = None;
                    if let Some(p) = self.player.as_mut() {
                        p.cruise = None;
                        (p.axes.throttle, p.axes.brake) = (0.0, 0.0);
                    }
                    (id, "{name} drives your bus now. Your brake still works.")
                }
                (News::Asked(id), _) => {
                    if !self.may_borrow(id) {
                        self.answer_wheel(false);
                        continue;
                    }
                    (
                        id,
                        "{name} lets you drive their bus: answer in the player list (game menu)",
                    )
                }
                (News::Driving(id), _) => {
                    self.release_vehicle_keys();
                    self.net.wheel.out_of_bus = 0.0;
                    (id, "You drive the bus of {name} now")
                }
                (News::Lost(id), _) => (id, "The connection to {name} is lost: the bus brakes"),
                (News::Ended(id), true) => {
                    (id, "Your bus is yours again: press a pedal to drive on")
                }
                (News::Ended(id), false) => {
                    self.back_at_own_wheel();
                    (id, "You no longer drive the bus of {name}")
                }
                (News::Refused(id), _) => (id, "{name} does not want to drive your bus"),
            };
            let name = (self.net.lan.as_ref())
                .and_then(|l| l.peers().find(|p| p.pose.id == id))
                .map(|p| p.pose.name.clone())
                .unwrap_or_else(|| id.to_string());
            self.service_msg = Some((tr_fill(text, &[("{name}", &name)]), 6.0));
        }
    }

    /// Can we drive the bus of player `id`: we are in it, it is here as itself, and our own
    /// is not in somebody else's hands.
    fn may_borrow(&self, id: u32) -> bool {
        let here = (self.net.remotes.remotes.get(&id)).is_some_and(|r| !r.stand_in && !r.fallback);
        here && self.player.is_some()
            && self.net.inside_remote == Some(id)
            && self.net.wheel.lending.peer().is_none()
    }

    fn answer_wheel(&mut self, yes: bool) {
        let told = self.net.wheel.borrowing.answer(yes);
        if let Some(lan) = self.net.lan.as_mut() {
            for (to, line) in &told.say {
                lan.command(*to, line);
            }
        }
    }

    /// The player list's lines about player `id` and a wheel: the text, and what it does
    /// (`wheel_do`). `aboard`: they are in our bus.
    pub(crate) fn wheel_lines(&self, id: u32, aboard: bool) -> Vec<(&'static str, &'static str)> {
        let w = &self.net.wheel;
        let mut out = Vec::new();
        if w.lending.peer() == Some(id) {
            out.push(("Take the wheel of my bus back", "back"));
        } else if aboard && w.lending.peer().is_none() && w.borrowing.owner().is_none() {
            out.push(("Let them drive my bus", "lend"));
        }
        if w.borrowing.asked_by() == Some(id) {
            out.push(("Drive their bus", "drive"));
            out.push(("No thanks", "refuse"));
        } else if w.borrowing.owner() == Some(id) {
            out.push(("Give their bus back", "leave"));
        }
        out
    }

    pub(crate) fn wheel_do(&mut self, what: &str, id: u32) {
        let w = &mut self.net.wheel;
        match what {
            "lend" => {
                let aboard = self.net.lan.as_ref().is_some_and(|l| {
                    let bus = self.player.as_ref().map(|p| &p.vehicle);
                    omsi_lan::passenger::aboard_inside(l, id, bus)
                });
                if aboard && w.borrowing.owner().is_none() && w.lending.offer(id) {
                    w.bus = self.player.as_ref().map(|p| p.uid);
                }
            }
            "back" if w.lending.peer() == Some(id) => {
                let driven = w.lending.driver().is_some();
                let news = w.lending.end().filter(|_| driven);
                self.wheel_news(news, None);
                self.work_shared_wheel();
            }
            "drive" if w.borrowing.asked_by() == Some(id) => {
                let may = self.may_borrow(id);
                self.answer_wheel(may);
            }
            "refuse" if w.borrowing.asked_by() == Some(id) => self.answer_wheel(false),
            "leave" if w.borrowing.owner() == Some(id) => {
                let news = w.borrowing.end();
                self.wheel_news(None, news);
                self.work_shared_wheel();
            }
            _ => log::warn!("LAN: wheel command not understood: {what:?}"),
        }
    }
}

#[cfg(test)]
#[path = "shared_wheel_tests.rs"]
mod tests;
