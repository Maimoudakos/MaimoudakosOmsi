//! Lending the wheel of our bus to another player, and taking the wheel of theirs.
//!
//! The owner's game goes on driving the bus: it alone simulates it, and takes the driver's
//! wheel, pedals and switches in place of its own player's (`omsi_net::control` carries them).
//! So taking the bus back is a thing of the owner's game alone and works at once, with or
//! without a connection.
//!
//! What the two games say to each other goes as commands (`LanSession::command`), which get
//! lost: each side says its line again until the other's answer shows that it was heard.
//!
//! ```text
//! owner                       driver
//! drive offer <n>      ->                    the player is asked
//!                      <-     drive yes <n>  (or `drive no <n>`)
//! drive go <n>         ->                    the inputs come, and are answered
//! drive offer <n + 1>  ->                    the link was lost and is back: the driver's game
//!                      <-     drive yes ...  agrees by itself, off the throttle
//! drive end <n>        ->                    the owner takes the bus back, at any time
//!                      <-     drive leave <n>  the driver gets up, at any time
//!
//!                      <-     drive ask <m>  a player asks for the wheel: the owner is asked
//! drive offer <n>      ->                    ... and lends it as above, which the driver's
//!                                            game agrees to by itself
//! drive deny <m>       ->                    ... or does not
//! ```
//!
//! `<m>` numbers what is asked for, and is no lending's.
//!
//! Two players may have each other's bus at once: two lendings, each numbered by the game that
//! owns its bus. So every word is one of the owner's or one of the driver's, never both: the
//! same number may well be under way the other way round.
//!
//! `<n>` numbers the lending. Whatever carries another number is from one that has ended and
//! moves nothing, however late it comes, and the numbers go up. A link that fails for longer
//! than `LOST` ends the driving but not the lending: the bus brakes to a stop, and goes on
//! under a new number once the driver is back with their foot off the throttle.

use omsi_net::control::{Axes, Body, ControlIn, Event, Inbox, Input, RATE, Reply, newer};
use std::fmt::Write;

/// Without a word from the driver for this long (s) the throttle is let go...
const SLACK: f32 = 0.25;
/// ... after this long the bus is braked and the switches are let go ...
const LOST: f32 = 1.0;
/// (the other's game has longer to begin with it) ...
const BEGINS: f32 = 3.0;
/// ... to a full stop, the brake going down over this long ...
const BRAKING: f32 = 1.5;
/// ... and after this long the lending is over.
const GONE: f32 = 15.0;
/// A line is said again this often (s).
const AGAIN: f32 = 0.5;
/// An offer nobody answers ends.
const OFFER: f32 = 60.0;
/// Asked for no more once it is not said for this long.
const UNASKED: f32 = 5.0;
/// The `end` or `leave` of a lending is said this often, for a link that loses some.
const ENDS: u32 = 4;
/// The throttle counts as let go below this.
const AT_REST: f32 = 0.05;

/// The longest a switch's release waits for the press to have lasted (s).
const PRESSED: f32 = 0.15;

/// How long a switch was held (s), said before its release: a link that is late brings both at
/// once, and the bus's script saw a press of one step, which a switch that wants to be held
/// misses. (A game that does not know this line passes over it. None: its name is too long.)
pub fn held_for(name: &str, seconds: f32) -> Option<String> {
    let ms = (seconds.clamp(0.0, PRESSED) * 1000.0).round();
    let said = format!("@w{ms} {name}");
    (ms > 0.0 && said.len() <= omsi_net::control::MAX_NAME).then_some(said)
}

fn was_held(said: &str) -> Option<(f32, &str)> {
    let (ms, name) = said.strip_prefix("@w")?.split_once(' ')?;
    let ms = ms.parse::<f32>().ok().filter(|ms| ms.is_finite())?;
    Some(((ms / 1000.0).clamp(0.0, PRESSED), name))
}

/// The switches worked from afar on their way to the bus: each press at once, and its release
/// once it has lasted as long as the driver held it.
#[derive(Debug, Default)]
struct Presses {
    clock: f32,
    /// What was pressed, and when.
    since: Vec<(String, f32)>,
    /// ... and when it may be let go.
    until: Vec<(String, f32)>,
}

impl Presses {
    /// Those of `events` that are due, in order; the rest stay. Nothing overtakes another of
    /// its own switch, and the mouse has one hand.
    fn due(&mut self, events: &mut Vec<Event>) -> Vec<Event> {
        let hand = |name: &str| match name.strip_prefix('@')?.chars().next()? {
            'm' | 'd' | 'n' | 'k' => Some(()),
            _ => None,
        };
        let mut waiting: Vec<String> = Vec::new();
        let (mut due, mut rest) = (Vec::new(), Vec::new());
        for e in std::mem::take(events) {
            let (held, name) = was_held(&e.name).map_or((None, &*e.name), |(s, n)| (Some(s), n));
            let same = |other: &String| {
                other.eq_ignore_ascii_case(name) || hand(other).is_some() && hand(name).is_some()
            };
            let until = (self.until.iter().find(|u| u.0 == name)).map_or(0.0, |u| u.1);
            let early = !e.down && held.is_none() && until > self.clock + 1.0e-3;
            if early || waiting.iter().any(same) {
                waiting.push(name.to_string());
                rest.push(e);
                continue;
            }
            self.until.retain(|u| u.0 != name);
            if let Some(held) = held {
                if let Some(k) = self.since.iter().position(|s| s.0 == name) {
                    let (name, since) = self.since.swap_remove(k);
                    self.until.push((name, since + held));
                }
                continue;
            }
            self.since.retain(|s| s.0 != name);
            if e.down {
                self.since.push((name.to_string(), self.clock));
            }
            due.push(e);
        }
        *events = rest;
        due
    }
}

/// A line of the handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    Offer,
    Yes,
    No,
    Go,
    /// The owner's end of it, and the driver's.
    End,
    Leave,
    Ask,
    Deny,
}

const WORDS: [(Word, &str); 8] = [
    (Word::Offer, "offer"),
    (Word::Yes, "yes"),
    (Word::No, "no"),
    (Word::Go, "go"),
    (Word::End, "end"),
    (Word::Leave, "leave"),
    (Word::Ask, "ask"),
    (Word::Deny, "deny"),
];

/// `drive <word> <n>`, or None for another command.
pub fn parse(text: &str) -> Option<(Word, u32)> {
    let (word, n) = text.strip_prefix("drive ")?.split_once(' ')?;
    let word = WORDS.iter().find(|w| w.1 == word)?.0;
    Some((word, n.trim().parse().ok().filter(|n| *n != 0)?))
}

fn line(word: Word, n: u32) -> String {
    let said = WORDS.iter().find(|w| w.0 == word).map_or("", |w| w.1);
    let mut s = String::new();
    let _ = write!(s, "drive {said} {n}");
    s
}

/// What a step has for the game: what to tell the others, and what became of the lending.
#[derive(Debug, Default)]
pub struct Told {
    pub say: Vec<(u32, String)>,
    pub news: Option<News>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    /// (the owner) Player drives our bus now.
    Lent(u32),
    /// (the driver) Player asks us to drive their bus.
    Asked(u32),
    /// (the driver) We drive the bus of player.
    Driving(u32),
    /// The link failed: the bus brakes.
    Lost(u32),
    /// It is over; the player it was with.
    Ended(u32),
    /// The player did not want to, or never answered.
    Refused(u32),
    /// (the owner) Player asks for our wheel.
    Wanted(u32),
    /// (the driver) The player does not give us theirs, or never answered.
    Denied(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Stage {
    #[default]
    None,
    /// The owner's offer; the driver's player is being asked.
    Offered,
    /// The driver said yes and waits for the go.
    Agreed,
    /// The bus is driven from afar.
    Driving,
    /// ... and was until the link failed.
    Lost,
}

/// A game begun again must not number on from where it was heard last.
fn first_number() -> u32 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |t| t.as_secs() as u32)
}

/// The ends still to be said: to whom, the lending's number, how often.
type Ends = Vec<(u32, u32, u32)>;

fn add_end(ends: &mut Ends, to: u32, n: u32, times: u32) {
    if ends.len() < 8 && !ends.iter().any(|e| (e.0, e.1) == (to, n)) {
        ends.push((to, n, times));
    }
}

fn say_ends(ends: &mut Ends, word: Word, again: bool, told: &mut Told) {
    if again {
        for e in ends.iter_mut() {
            told.say.push((e.0, line(word, e.1)));
            e.2 -= 1;
        }
        ends.retain(|e| e.2 > 0);
    }
}

/// Our bus, and who drives it.
#[derive(Debug, Default)]
pub struct Lending {
    stage: Stage,
    peer: u32,
    n: u32,
    /// Seconds in this stage; since the driver was heard; since our line was said.
    age: f32,
    silent: f32,
    said: f32,
    inbox: Inbox,
    /// Where the pedals were left when the link failed, until the driver's come again.
    left: Option<Axes>,
    /// The switches the driver holds down.
    held: Vec<String>,
    events: Vec<Event>,
    presses: Presses,
    ends: Ends,
}

impl Lending {
    /// Who has our wheel, or had it until the link failed.
    pub fn driver(&self) -> Option<u32> {
        matches!(self.stage, Stage::Driving | Stage::Lost).then_some(self.peer)
    }

    /// Whom the bus was offered to, or who drives it.
    pub fn peer(&self) -> Option<u32> {
        (self.stage != Stage::None).then_some(self.peer)
    }

    /// Offer our wheel to player `to`.
    pub fn offer(&mut self, to: u32) -> bool {
        if self.stage != Stage::None || to == 0 {
            return false;
        }
        if self.n == 0 {
            self.n = first_number();
        }
        self.left = None;
        self.peer = to;
        self.begin(Stage::Offered);
        true
    }

    /// A new number, so that what the last one left on its way is not listened to.
    fn begin(&mut self, stage: Stage) {
        (self.stage, self.n) = (stage, self.n.wrapping_add(1).max(1));
        (self.age, self.silent, self.said) = (0.0, 0.0, AGAIN);
        self.inbox = Inbox::default();
    }

    /// Our wheel back, now.
    pub fn end(&mut self) -> Option<News> {
        let peer = self.peer()?;
        self.release();
        add_end(&mut self.ends, peer, self.n, ENDS);
        self.stage = Stage::None;
        Some(News::Ended(peer))
    }

    /// The switches held go up as if the driver had let them go.
    fn release(&mut self) {
        for name in self.held.drain(..) {
            self.events.push(Event { down: false, name });
        }
    }

    pub fn hear(&mut self, from: u32, word: Word, n: u32) -> Option<News> {
        let theirs = self.stage != Stage::None && from == self.peer;
        let ours = theirs && n == self.n;
        let asked = matches!(self.stage, Stage::Offered | Stage::Lost);
        match word {
            Word::Yes if ours && asked => {
                (self.stage, self.age, self.silent, self.said) = (Stage::Driving, 0.0, 0.0, AGAIN);
                Some(News::Lent(from))
            }
            // (the go was lost: it is said again)
            Word::Yes if ours => {
                self.said = AGAIN;
                None
            }
            // (they have not heard that it is over)
            Word::Yes => {
                add_end(&mut self.ends, from, n, 1);
                None
            }
            // (a driver we lost may not have heard the new number)
            Word::No | Word::Leave
                if ours || theirs && self.stage == Stage::Lost && n.wrapping_add(1) == self.n =>
            {
                self.release();
                let was = std::mem::take(&mut self.stage);
                Some(match was {
                    Stage::Offered => News::Refused(from),
                    _ => News::Ended(from),
                })
            }
            _ => None,
        }
    }

    /// An input that came: taken only from the driver, under this lending's number.
    pub fn input(&mut self, c: ControlIn) {
        let Body::Drive(drive) = c.body else { return };
        if self.stage != Stage::Driving || c.from != self.peer || c.epoch != self.n {
            return;
        }
        let Some(new) = self.inbox.take(drive) else {
            return;
        };
        self.silent = 0.0;
        for e in new {
            self.held.retain(|h| *h != e.name);
            if e.down {
                self.held.push(e.name.clone());
            }
            self.events.push(e);
        }
    }

    pub fn step(&mut self, dt: f32) -> Told {
        let mut told = Told::default();
        if self.stage == Stage::None && self.ends.is_empty() {
            return told;
        }
        self.age += dt;
        self.silent += dt;
        self.said += dt;
        self.presses.clock += dt;
        let again = self.said >= AGAIN;
        if again {
            self.said = 0.0;
        }
        say_ends(&mut self.ends, Word::End, again, &mut told);
        match self.stage {
            Stage::Offered => {
                if self.age > OFFER {
                    self.end();
                    told.news = Some(News::Refused(self.peer));
                } else if again {
                    told.say.push((self.peer, line(Word::Offer, self.n)));
                }
            }
            Stage::Driving => {
                // (said until the first input shows that it was heard)
                if again && self.inbox.reply().applied == 0 {
                    told.say.push((self.peer, line(Word::Go, self.n)));
                }
                // (the driver's game has a moment to begin)
                let patience = if self.inbox.reply().applied == 0 {
                    BEGINS
                } else {
                    LOST
                };
                if self.silent > patience {
                    self.release();
                    if self.inbox.reply().applied != 0 {
                        self.left = Some(self.inbox.axes());
                    }
                    self.begin(Stage::Lost);
                    told.news = Some(News::Lost(self.peer));
                }
            }
            Stage::Lost => {
                if self.age > GONE {
                    told.news = self.end();
                } else if again {
                    told.say.push((self.peer, line(Word::Offer, self.n)));
                }
            }
            Stage::None | Stage::Agreed => {}
        }
        told
    }

    /// The wheel and the pedals as the driver has them, or as a link that failed leaves them.
    /// None: our own player's count (until the driver's first input, too).
    pub fn axes(&self) -> Option<Axes> {
        let braking = |mut a: Axes, age: f32| {
            (a.throttle, a.clutch) = (0.0, 0.0);
            a.brake = a.brake.max((age / BRAKING).min(1.0));
            a
        };
        match self.stage {
            Stage::Driving if self.inbox.reply().applied == 0 => {
                // (back after a link that failed: standing, or nearly)
                self.left.map(|a| braking(a, BRAKING))
            }
            Stage::Driving => {
                let mut a = self.inbox.axes();
                if self.silent > SLACK {
                    a.throttle = 0.0;
                }
                Some(a)
            }
            Stage::Lost => Some(braking(self.left.unwrap_or_default(), self.age)),
            _ => None,
        }
    }

    /// The switches to work, in order.
    pub fn take_events(&mut self) -> Vec<Event> {
        if self.stage != Stage::Driving {
            // (it is over: all is let go now)
            self.presses = Presses::default();
            let mut all = std::mem::take(&mut self.events);
            all.retain(|e| was_held(&e.name).is_none());
            return all;
        }
        self.presses.due(&mut self.events)
    }

    /// What our bus's state goes to the driver with (`LanSession::answer_driver`).
    pub fn answer(&self) -> Option<(u32, u32, Reply)> {
        (self.stage == Stage::Driving).then(|| (self.peer, self.n, self.inbox.reply()))
    }
}

/// The bus of another player, driven by us.
#[derive(Debug, Default)]
pub struct Borrowing {
    stage: Stage,
    peer: u32,
    n: u32,
    age: f32,
    silent: f32,
    said: f32,
    due: f32,
    /// The owner offers the wheel again after a link that failed.
    again: bool,
    /// It has answered an input of this lending.
    heard: bool,
    input: Input,
    ends: Ends,
}

impl Borrowing {
    /// Whose bus we drive, or drove until the link failed.
    pub fn owner(&self) -> Option<u32> {
        matches!(self.stage, Stage::Driving | Stage::Lost).then_some(self.peer)
    }

    /// Who waits for our answer.
    pub fn asked_by(&self) -> Option<u32> {
        (self.stage == Stage::Offered).then_some(self.peer)
    }

    pub fn driving(&self) -> bool {
        self.stage == Stage::Driving
    }

    /// Our player's answer to the offer.
    pub fn answer(&mut self, yes: bool) -> Told {
        let mut told = Told::default();
        if self.stage == Stage::Offered {
            if yes {
                (self.stage, self.age, self.said) = (Stage::Agreed, 0.0, AGAIN);
            } else {
                told.say.push((self.peer, line(Word::No, self.n)));
                self.stage = Stage::None;
            }
        }
        told
    }

    /// We get up from the wheel.
    pub fn end(&mut self) -> Option<News> {
        if self.stage == Stage::None {
            return None;
        }
        add_end(&mut self.ends, self.peer, self.n, ENDS);
        self.stage = Stage::None;
        self.input = Input::default();
        Some(News::Ended(self.peer))
    }

    pub fn hear(&mut self, from: u32, word: Word, n: u32) -> Option<News> {
        let ours = self.stage != Stage::None && from == self.peer;
        match word {
            Word::Offer if self.stage == Stage::None => {
                // (one we said no to, or got up from, still being said)
                if from == self.peer && !newer(n, self.n) {
                    add_end(&mut self.ends, from, n, 1);
                    return None;
                }
                (self.stage, self.peer, self.n) = (Stage::Offered, from, n);
                (self.age, self.silent) = (0.0, 0.0);
                Some(News::Asked(from))
            }
            Word::Offer if ours && self.stage == Stage::Offered => {
                (self.n, self.silent) = (n, 0.0);
                None
            }
            // the owner's game lost us, and has the bus braked: on from there
            Word::Offer if ours && newer(n, self.n) => {
                let was = self.stage;
                (self.n, self.again) = (n, true);
                (self.stage, self.age) = (Stage::Lost, 0.0);
                self.input = Input::default();
                (was == Stage::Driving).then_some(News::Lost(from))
            }
            Word::Go if ours && n == self.n && self.stage == Stage::Agreed => {
                (self.stage, self.age, self.silent) = (Stage::Driving, 0.0, 0.0);
                (self.input, self.due) = (Input::default(), 0.0);
                (self.again, self.heard) = (false, false);
                Some(News::Driving(from))
            }
            Word::End if ours && !newer(self.n, n) => {
                let was = self.stage;
                self.stage = Stage::None;
                self.input = Input::default();
                (was != Stage::Offered).then_some(News::Ended(from))
            }
            _ => None,
        }
    }

    /// The owner's answer came.
    pub fn reply(&mut self, c: &ControlIn) {
        if let (Body::Reply(r), true) = (&c.body, self.stage == Stage::Driving) {
            if c.from == self.peer && c.epoch == self.n {
                (self.silent, self.heard) = (0.0, true);
                self.input.outbox.confirm(r.events);
            }
        }
    }

    /// A switch of the bus we drive. False: it does not get there.
    pub fn press(&mut self, name: &str, down: bool) -> bool {
        self.stage == Stage::Driving && self.input.outbox.push(name, down)
    }

    /// A step, with where our wheel and pedals are. The input to send now, if one is due:
    /// to whom, the lending's number, and what (`LanSession::send_drive`).
    pub fn step(&mut self, dt: f32, axes: Axes) -> (Told, Option<(u32, u32, &mut Input)>) {
        let mut told = Told::default();
        self.age += dt;
        self.silent += dt;
        self.said += dt;
        let again = self.said >= AGAIN;
        if again {
            self.said = 0.0;
        }
        say_ends(&mut self.ends, Word::Leave, again, &mut told);
        match self.stage {
            Stage::Lost if self.again && at_rest(axes) => {
                (self.stage, self.age, self.said) = (Stage::Agreed, 0.0, AGAIN);
            }
            Stage::Agreed if self.age > GONE => told.news = self.end(),
            Stage::Agreed if again => told.say.push((self.peer, line(Word::Yes, self.n))),
            // (the owner's game is gone, or is one that lends nothing)
            Stage::Offered if self.silent > GONE => self.stage = Stage::None,
            Stage::Driving => {
                if self.silent > if self.heard { LOST } else { BEGINS } {
                    (self.stage, self.age, self.again) = (Stage::Lost, 0.0, false);
                    self.input = Input::default();
                    told.news = Some(News::Lost(self.peer));
                }
            }
            Stage::Lost if self.age > GONE => told.news = self.end(),
            _ => {}
        }
        if self.stage != Stage::Driving {
            return (told, None);
        }
        self.input.axes = axes;
        self.due += dt;
        if self.due + 1.0e-3 < 1.0 / RATE {
            return (told, None);
        }
        self.due = (self.due - 1.0 / RATE).clamp(0.0, 1.0 / RATE);
        (told, Some((self.peer, self.n, &mut self.input)))
    }
}

/// The wheel asked for: that of another's bus by us, and ours by the others.
#[derive(Debug, Default)]
pub struct Asking {
    /// Whom we ask, for how long, and since when our line was last said.
    to: Option<(u32, f32, f32)>,
    n: u32,
    wanted: Vec<Wanted>,
    /// The last of each player's that is answered, and whether they were denied.
    answered: Vec<(u32, u32, bool)>,
}

#[derive(Debug)]
struct Wanted {
    from: u32,
    n: u32,
    silent: f32,
}

impl Asking {
    /// Whose wheel we ask for.
    pub fn of(&self) -> Option<u32> {
        self.to.map(|t| t.0)
    }

    pub fn ask(&mut self, to: u32) {
        if self.to.is_none() && to != 0 {
            if self.n == 0 {
                self.n = first_number();
            }
            self.n = self.n.wrapping_add(1).max(1);
            self.to = Some((to, 0.0, AGAIN));
        }
    }

    /// We do not ask any more. (The owner's game hears no more of it, and forgets it.)
    pub fn stop(&mut self) {
        self.to = None;
    }

    /// Whether player `from` waits for our answer.
    pub fn wanted_by(&self, from: u32) -> bool {
        self.wanted.iter().any(|w| w.from == from)
    }

    /// Everybody who waits is answered: denied, but for the player `yes` who gets the wheel.
    pub fn answer(&mut self, yes: Option<u32>) -> Told {
        let waiting: Vec<u32> = self.wanted.iter().map(|w| w.from).collect();
        let mut told = Told::default();
        for from in waiting {
            told.say
                .extend(self.answer_one(from, Some(from) == yes).say);
        }
        told
    }

    pub fn answer_one(&mut self, from: u32, yes: bool) -> Told {
        let mut told = Told::default();
        if let Some(k) = self.wanted.iter().position(|w| w.from == from) {
            let n = self.wanted.remove(k).n;
            self.answered.retain(|a| a.0 != from);
            self.answered.push((from, n, !yes));
            if !yes {
                told.say.push((from, line(Word::Deny, n)));
            }
        }
        told
    }

    /// A line from player `from`, and what there is to say to it.
    pub fn hear(&mut self, from: u32, word: Word, n: u32) -> Told {
        let mut told = Told::default();
        match word {
            Word::Ask => {
                let last = self.answered.iter().find(|a| a.0 == from);
                if let Some(&(_, _, denied)) = last.filter(|a| !newer(n, a.1)) {
                    // (they have not heard our answer)
                    if denied {
                        told.say.push((from, line(Word::Deny, n)));
                    }
                } else if let Some(w) = self.wanted.iter_mut().find(|w| w.from == from) {
                    (w.n, w.silent) = (n, 0.0);
                } else if self.wanted.len() < 32 {
                    self.wanted.push(Wanted {
                        from,
                        n,
                        silent: 0.0,
                    });
                    told.news = Some(News::Wanted(from));
                }
            }
            Word::Deny if self.of() == Some(from) && n == self.n => {
                self.stop();
                told.news = Some(News::Denied(from));
            }
            _ => {}
        }
        told
    }

    pub fn step(&mut self, dt: f32) -> Told {
        let mut told = Told::default();
        self.wanted.retain_mut(|w| {
            w.silent += dt;
            w.silent < UNASKED
        });
        if let Some((to, age, said)) = self.to.as_mut() {
            let to = *to;
            *age += dt;
            *said += dt;
            if *age > OFFER {
                self.stop();
                told.news = Some(News::Denied(to));
            } else if *said >= AGAIN {
                *said = 0.0;
                told.say.push((to, line(Word::Ask, self.n)));
            }
        }
        told
    }
}

/// A foot off the throttle: what is held from before must not move the bus taken over. (A
/// brake held is no harm, and the keys' own may stay on by itself.)
fn at_rest(a: Axes) -> bool {
    a.throttle < AT_REST
}

#[cfg(test)]
#[path = "control_tests.rs"]
mod tests;
