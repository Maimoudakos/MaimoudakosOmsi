//! The wheel of our bus lent to another player, and theirs in our hands: what the session's
//! side of it (`omsi_lan::shared_wheel`) asks of the game.

use super::*;
use omsi_lan::control::{News, Word};
use omsi_lan::shared_wheel::{self as wheel, Both, Frame};

impl crate::app::NetState {
    /// The bus our player drives, for the displays: their own (`player`) or another's.
    pub(crate) fn driven<'a>(
        &'a self,
        player: Option<&'a crate::player::Player>,
    ) -> Option<wheel::Driven<'a>> {
        (self.wheel).driven(&self.remotes, player.map(|p| &p.vehicle))
    }
}

impl App {
    /// A line of the handshake from player `from`.
    pub(crate) fn wheel_word(&mut self, from: u32, word: Word, n: u32) {
        let news = (self.net.wheel).hear(self.net.lan.as_mut(), from, word, n);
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
            None => w.over(),
        };
        self.wheel_news(news);
        self.leave_seat();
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

    /// The driver's seat of our bus is the driver's: our player stands up beside it.
    fn leave_seat(&mut self) {
        let lent = self.net.wheel.lending.driver().is_some();
        if lent && self.session.on_foot.is_none() && self.player.is_some() {
            // (who drives it is the news, not the keys on foot)
            let msg = self.service_msg.take();
            self.stand_up(true);
            self.service_msg = msg;
            self.net.wheel.got_up = true;
        }
    }

    /// Our bus is ours again: back in its seat, for one who got up for its driver and is still
    /// in the bus (or could not stay in it: a cab without a place to stand).
    fn seat_again(&mut self) {
        if !std::mem::take(&mut self.net.wheel.got_up) {
            return;
        }
        let bus = self.foot_bus();
        if bus.is_some_and(|b| b != crate::humans::BusId::Player) {
            // (in another's bus by now, perhaps at its wheel)
            return;
        }
        let inside = bus.is_some();
        let stand = (self.session.humans.as_mut())
            .zip(self.player.as_ref())
            .and_then(|(h, p)| h.driver_stand(&p.vehicle));
        if inside || stand.is_none() {
            self.back_to_bus();
        }
    }

    /// Another player has the driver's seat of our bus, which is said.
    pub(crate) fn seat_taken(&mut self) -> bool {
        let taken = self.net.wheel.lending.driver().is_some();
        if taken {
            let text = omsi_ui::i18n::tr_fill(wheel::SEAT_TAKEN, &[]);
            self.service_msg = Some((text, 4.0));
        }
        taken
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
            let Some(p) = self.player.as_mut() else {
                return;
            };
            // (our player's own pedals may be those of the bus we drive)
            let theirs = p.wheel.away().then(|| p.axes.clone());
            p.wheel.let_in(true);
            self.work_afar(&e.name, e.down);
            if let Some(p) = self.player.as_mut() {
                p.wheel.let_in(false);
                if let Some(axes) = theirs {
                    p.axes = axes;
                }
            }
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
            wheel::FLASH => {
                if let Some(p) = self.player.as_mut() {
                    p.high_beam_flash(down);
                }
            }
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
                    self.net.wheel.asking.stop();
                    self.net.wheel.answer(self.net.lan.as_mut(), false);
                    continue;
                }
                // (what we asked for)
                News::Asked(id) if self.net.wheel.asking.of() == Some(id) => {
                    self.net.wheel.asking.stop();
                    self.net.wheel.answer(self.net.lan.as_mut(), true);
                    continue;
                }
                News::Wanted(id) if self.player.is_none() || !self.rides_with_us(id) => {
                    self.net.wheel.deny(self.net.lan.as_mut(), id);
                    continue;
                }
                // (at the wheel of another's bus the keys held are that bus's, and go on)
                News::Lent(_) if self.net.wheel.borrowing.owner().is_some() => {
                    self.input.autopilot = None;
                    if let Some(p) = self.player.as_mut() {
                        p.cruise = None;
                    }
                }
                News::Lent(_) => {
                    self.release_vehicle_keys();
                    self.input.dragging = false;
                    self.input.autopilot = None;
                    if let Some(p) = self.player.as_mut() {
                        p.release();
                        p.cruise = None;
                        (p.axes.throttle, p.axes.brake) = (0.0, 0.0);
                    }
                }
                // (the keys held are the other bus's)
                News::Driving(id) => {
                    self.release_vehicle_keys();
                    let bus = self.net.remotes.remotes.get(&id).map(|b| b.vehicle());
                    let ahead = bus.and_then(|b| crate::player::wheel::seat_camera(b, 0));
                    if let (Some(f), Some((_, c))) = (self.session.on_foot.as_mut(), ahead) {
                        f.look_ahead(c.yaw, c.pitch);
                    }
                }
                News::Ended(_) if own => self.seat_again(),
                News::Ended(_) => self.release_vehicle_keys(),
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

    /// While a wheel is lent, the views out of the own bus's seats are neither its owner's nor
    /// those of who drives the other one: the driver's view is the one out of their own eyes.
    fn keeps_to_foot_view(&mut self, name: &str) -> bool {
        let w = &self.net.wheel;
        let lent = w.lending.driver().or(w.borrowing.owner()).is_some();
        let Some(f) = self.session.on_foot.as_mut().filter(|_| lent) else {
            return false;
        };
        match name {
            "view_set_driver" | "view_driver" => {
                f.cam = crate::on_foot::FootCam::First;
                self.view = "foot".into();
            }
            _ => return wheel::is_seat_view_action(name),
        }
        true
    }

    /// A camera action at the wheel of another player's bus: that bus's views, and none of our
    /// own's. False: another action, or we drive none.
    pub(crate) fn camera_afar(&mut self, name: &str) -> bool {
        let driven = self.net.wheel.borrowing.owner();
        let bus = driven.and_then(|id| self.net.remotes.remotes.get(&id));
        let (Some(bus), Some(p), Some(f)) = (
            bus.map(|b| b.vehicle()),
            self.player.as_mut().filter(|p| p.wheel.away()),
            self.session.on_foot.as_mut(),
        ) else {
            return self.keeps_to_foot_view(name);
        };
        use crate::on_foot::FootCam;
        let was = p.wheel.shot();
        let view = p.wheel.view(bus, name, f.cam == FootCam::Free);
        let text = match &view {
            wheel::View::Other => return false,
            wheel::View::Free => {
                // (from here on as from the own bus)
                f.cam = FootCam::Free;
                return false;
            }
            wheel::View::Shown(text) | wheel::View::Ahead(text) => text.clone(),
        };
        if std::mem::replace(&mut f.cam, FootCam::First) == FootCam::Free {
            f.eye = None;
        }
        self.view = "foot".into();
        if was != p.wheel.shot() || name.starts_with("view_reset") {
            self.cam.view_zoom.remove("foot");
            p.arm.reset();
        }
        if let wheel::View::Ahead(_) = view {
            let camera = p.wheel.camera().and_then(|k| wheel::seat_camera(bus, k));
            if let Some((_, c)) = camera {
                f.look_ahead(c.yaw, c.pitch);
            }
        }
        if name == "view_reset_all_directions" {
            self.cam.orbit = None;
        }
        if name == "view_set_schedule" {
            self.menus.timetable = !self.menus.timetable;
        }
        if let Some(text) = text {
            self.service_msg = Some((omsi_ui::i18n::tr_fill(&text, &[]), 2.0));
        }
        true
    }

    /// The bus we drive is another player's, and seen from outside.
    pub(crate) fn outside_afar(&self) -> bool {
        let seen = self.player.as_ref().is_some_and(|p| p.wheel.outside());
        seen && self.view == "foot"
    }

    /// How far the outside camera stands from the bus driven.
    pub(crate) fn orbit_driven(&self) -> f32 {
        let bus = self.net.driven(self.player.as_ref());
        let reach = bus.map_or(0.0, |d| d.vehicle.orbit_reach() as f32);
        (self.cam.orbit).unwrap_or_else(|| omsi_scene::camera_util::orbit_default(reach))
    }

    /// The camera at a view of that bus but out of its driver's eyes, once the frame has the
    /// bus where it is drawn: the own bus's cameras, asked for that one.
    pub(crate) fn shot_afar(&mut self, dt: f32) {
        let driven = self.net.wheel.borrowing.owner();
        let bus = driven.and_then(|id| self.net.remotes.remotes.get_mut(&id));
        let (Some(bus), Some(p), Some(cam), "foot") =
            (bus, self.player.as_mut(), self.camera.as_mut(), &*self.view)
        else {
            return;
        };
        let (shot, turned) = (p.wheel.shot(), p.wheel.turned());
        if shot != Some(wheel::Shot::Cinema) {
            self.cam.cinema = None;
        }
        let (view, seat) = match shot {
            Some(wheel::Shot::Passenger(k)) => ("pax", k),
            Some(wheel::Shot::Outside | wheel::Shot::Cinema) => ("outside", 0),
            _ => return,
        };
        // (its cameras are those of its own files: the views set up here are our bus's)
        std::mem::swap(&mut p.vehicle, bus.vehicle_mut());
        let choice = std::mem::replace(&mut p.cam_choice, (0, seat));
        let views = std::mem::take(&mut p.own_views);
        let base = omsi_render::Camera {
            fov_deg: 60.0,
            ..*cam
        };
        let dist = self.cam.orbit_dist(Some(p));
        *cam = p.camera_look(view, &base, turned, dist);
        let zoom = crate::app_impl::with_zoom_hold(
            self.cam.view_zoom.get("foot").copied(),
            self.cam.zoom_hold.factor,
        );
        cam.fov_deg = crate::app_impl::drawn_fov(cam.fov_deg, None, self.settings.fov, zoom);
        if let (Some(w), "outside") = (self.world.as_ref(), view) {
            *cam = if shot == Some(wheel::Shot::Cinema) {
                let director = self
                    .cam
                    .cinema
                    .get_or_insert_with(crate::cinematic::Director::new);
                director.frame(dt, p, w)
            } else {
                p.camera_clipped(*cam, w, dist, dt, self.settings.camera_collision)
            };
        }
        std::mem::swap(&mut p.vehicle, bus.vehicle_mut());
        (p.cam_choice, p.own_views) = (choice, views);
    }

    /// The switch of the bus we drive under the cursor: its part and its event.
    pub(crate) fn switch_afar(&self) -> Option<(Option<usize>, String)> {
        let id = self.net.wheel.borrowing.owner()?;
        let bus = self.net.remotes.remotes.get(&id)?;
        if self.view != "foot" || self.outside_afar() {
            return None;
        }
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

    /// Can we drive the bus of player `id`: we are in it, and it is here as itself. (Our own may
    /// be in somebody else's hands, theirs too.)
    fn may_borrow(&self, id: u32) -> bool {
        let here = (self.net.remotes.remotes.get(&id)).is_some_and(|r| !r.stand_in && !r.fallback);
        here && self.player.is_some() && self.net.inside_remote == Some(id)
    }

    /// Player `id` is in our bus.
    fn rides_with_us(&self, id: u32) -> bool {
        let bus = self.player.as_ref().map(|p| &p.vehicle);
        (self.net.lan.as_ref()).is_some_and(|l| omsi_lan::passenger::aboard_inside(l, id, bus))
    }

    /// The player list's lines about player `id` and a wheel.
    pub(crate) fn wheel_lines(&self, id: u32) -> Vec<(&'static str, &'static str)> {
        let w = &self.net.wheel;
        w.lines(id, self.rides_with_us(id), self.may_borrow(id))
    }

    /// One of them clicked.
    pub(crate) fn wheel_do(&mut self, what: &str, id: u32) {
        // (what the list says may have changed since)
        if !self.wheel_lines(id).iter().any(|l| l.1 == what) {
            return;
        }
        let may = self.may_borrow(id);
        let bus = self.player.as_ref().map(|p| p.uid);
        let w = &mut self.net.wheel;
        let news = match what {
            "back" => {
                let driven = w.lending.driver().is_some();
                (w.lending.end().filter(|_| driven), None)
            }
            "leave" => (None, w.borrowing.end()),
            "lend" => return w.offer(self.net.lan.as_mut(), id, bus),
            "deny" => return w.deny(self.net.lan.as_mut(), id),
            "ask" => return w.ask(id),
            "unask" => return w.asking.stop(),
            _ => return w.answer(self.net.lan.as_mut(), may && what == "drive"),
        };
        self.wheel_news(news);
        self.work_shared_wheel();
    }
}

#[cfg(test)]
#[path = "shared_wheel_tests.rs"]
mod tests;
