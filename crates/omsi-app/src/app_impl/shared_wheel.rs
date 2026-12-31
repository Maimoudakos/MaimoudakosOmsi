//! The wheel of our bus lent to another player, and theirs in our hands: what the session's
//! side of it (`omsi_lan::shared_wheel`) asks of the game.

use super::*;
use omsi_lan::control::{News, Word};
use omsi_lan::shared_wheel::{self as wheel, Both, Frame};

impl App {
    /// A line of the handshake from player `from`.
    pub(crate) fn wheel_word(&mut self, from: u32, word: Word, n: u32) {
        let news = self.net.wheel.hear(from, word, n);
        self.wheel_news(news);
    }

    /// Once a frame, after the session's own.
    pub(crate) fn tick_wheel(&mut self, dt: f32) {
        let w = &mut self.net.wheel;
        let news = match self.net.lan.as_mut() {
            Some(lan) => {
                let foot = self.session.on_foot.as_ref();
                let frame = Frame {
                    bus: self.player.as_ref().map(|p| p.uid),
                    aboard: (foot.and_then(|f| f.bus_aboard()))
                        .and_then(crate::humans::remote_bus_player),
                    paused: self.paused,
                };
                let sent = self.player.as_mut().map(|p| p.wheel.take_sent());
                w.step(lan, dt, &frame, sent.unwrap_or_default())
            }
            // (the session is over: each has their own bus again)
            None => {
                let (lent, driven) = (w.lending.driver(), w.borrowing.owner());
                let (ours, theirs) = (w.lending.end(), w.borrowing.end());
                (lent.and(ours), driven.and(theirs))
            }
        };
        self.wheel_news(news);
        self.work_shared_wheel();
        let me = self.net.lan.as_ref().map_or(0, |l| l.my_id);
        let lent_to = self.net.wheel.lending.driver();
        let guest = omsi_lan::walkers::guest(&self.net.remotes, me, lent_to);
        if let (Some(w), Some(r), Some(scene)) = (
            self.world.as_deref(),
            self.renderer.as_ref(),
            self.scene.as_mut(),
        ) {
            let guest = guest.zip(self.player.as_ref().map(|p| &p.vehicle));
            self.gfx.sim_view.lan.seat_guest(w, r, scene, guest);
        }
    }

    /// The bus as it is driven from the next step on.
    fn work_shared_wheel(&mut self) {
        let w = &mut self.net.wheel;
        let (axes, events) = (w.lending.axes(), w.lending.take_events());
        if let Some(p) = self.player.as_mut() {
            if let Some(id) = w.borrowing.owner() {
                let bus = self.net.remotes.remotes.get(&id);
                let (kmh, lock) = bus.map_or((0.0, 0.0), |b| {
                    let ty = &b.vehicle().ty;
                    (b.last.speed_kmh, ty.def.inv_min_turn_radius)
                });
                p.wheel.drive_other(kmh, lock);
            } else {
                p.wheel.drive_own();
            }
            p.wheel.set_afar(axes);
        }
        for e in events {
            self.work_afar(&e.name, e.down);
        }
    }

    /// A switch the driver of our bus worked.
    fn work_afar(&mut self, name: &str, down: bool) {
        if let Some(hand) = wheel::Hand::parse(name) {
            if let Some(p) = self.player.as_mut() {
                p.hand_from_afar(hand, down);
            }
            return;
        }
        match name {
            wheel::FLASH => drop(self.game_action_pressed("headlight_flash", down)),
            wheel::SERVICE if down => self.toggle_service(),
            wheel::GEAR_UP | wheel::GEAR_DOWN if down => {
                self.shift_gear(name == wheel::GEAR_UP);
            }
            _ => match self.player.as_mut() {
                Some(p) if name == wheel::SALOON && down => drop(p.toggle_saloon_lights()),
                Some(p) if !name.starts_with('@') => p.work_from_afar(name, down),
                _ => {}
            },
        }
    }

    fn wheel_news(&mut self, (ours, theirs): Both) {
        for (news, own) in [(ours, true), (theirs, false)] {
            let Some(news) = news else { continue };
            log::info!("LAN: the wheel of our bus ({own}) or theirs: {news:?}");
            match news {
                News::Asked(id) if !self.may_borrow(id) => {
                    self.net.wheel.answer(self.net.lan.as_mut(), false);
                    continue;
                }
                News::Lent(_) => {
                    self.release_vehicle_keys();
                    self.input.autopilot = None;
                    if let Some(p) = self.player.as_mut() {
                        p.cruise = None;
                        (p.axes.throttle, p.axes.brake) = (0.0, 0.0);
                    }
                }
                // (the keys held are the other bus's)
                News::Driving(id) => {
                    self.release_vehicle_keys();
                    let bus = self.net.remotes.remotes.get(&id).map(|b| b.vehicle());
                    let ahead = bus.and_then(crate::player::wheel::seat_camera);
                    if let (Some(f), Some(c)) = (self.session.on_foot.as_mut(), ahead) {
                        f.look_ahead(c.yaw, c.pitch);
                    }
                }
                News::Ended(_) if !own => self.release_vehicle_keys(),
                _ => {}
            }
            let (id, text) = wheel::notice(news, own);
            let name = (self.net.lan.as_ref())
                .and_then(|l| l.peers().find(|p| p.pose.id == id))
                .map_or_else(|| id.to_string(), |p| p.pose.name.clone());
            let text = omsi_ui::i18n::tr_fill(text, &[("{name}", &name)]);
            self.service_msg = Some((text, 6.0));
        }
    }

    /// The switch of the bus we drive under the cursor: its part and its event.
    pub(crate) fn switch_afar(&self) -> Option<(Option<usize>, String)> {
        let id = self.net.wheel.borrowing.owner()?;
        let bus = self.net.remotes.remotes.get(&id)?;
        let (o, d, spread) = self.cursor_ray_now()?;
        crate::player::switch_from_cab(bus.vehicle(), o, d, spread)
    }

    /// The left mouse button in another player's bus: the switches are ours while we drive it.
    pub(crate) fn click_afar(&mut self, pressed: bool) {
        let (dx, dy) = std::mem::take(&mut self.input.drag_delta);
        let held = std::mem::take(&mut self.input.dragging);
        let found = if pressed { self.switch_afar() } else { None };
        let Some(p) = self.player.as_mut() else {
            return;
        };
        if pressed {
            self.input.dragging = found.is_some_and(|(part, ev)| p.wheel.grab(part, &ev));
        } else if held {
            p.drag(dx, dy);
            p.wheel.let_go(self.input.buttons_held.1);
        }
    }

    /// The mouse wheel over a switch of the bus we drive. False: there is none.
    pub(crate) fn notch_afar(&mut self, by: f32) -> bool {
        // (as in the own bus: the wheel turns the front part's switches)
        let Some((None, ev)) = self.switch_afar() else {
            return false;
        };
        if let Some(p) = self.player.as_mut() {
            p.wheel.notch(by, &ev);
        }
        true
    }

    /// Can we drive the bus of player `id`: we are in it, it is here as itself, and our own
    /// is not in somebody else's hands.
    fn may_borrow(&self, id: u32) -> bool {
        let here = (self.net.remotes.remotes.get(&id)).is_some_and(|r| !r.stand_in && !r.fallback);
        here && self.player.is_some()
            && self.net.inside_remote == Some(id)
            && self.net.wheel.lending.peer().is_none()
    }

    /// A line of the player list about player `id` (`SharedWheel::lines`).
    pub(crate) fn wheel_do(&mut self, what: &str, id: u32) {
        let may = self.may_borrow(id);
        let bus = self.player.as_ref();
        let aboard = (self.net.lan.as_ref())
            .is_some_and(|l| omsi_lan::passenger::aboard_inside(l, id, bus.map(|p| &p.vehicle)));
        let w = &mut self.net.wheel;
        // (what the list says may have changed since)
        if !w.lines(id, aboard).iter().any(|l| l.1 == what) {
            return;
        }
        let news = match what {
            "back" => {
                let driven = w.lending.driver().is_some();
                (w.lending.end().filter(|_| driven), None)
            }
            "leave" => (None, w.borrowing.end()),
            "lend" => return w.offer(id, bus.map(|p| p.uid)),
            _ => return w.answer(self.net.lan.as_mut(), may && what == "drive"),
        };
        self.wheel_news(news);
        self.work_shared_wheel();
    }
}

#[cfg(test)]
#[path = "shared_wheel_tests.rs"]
mod tests;
