//! Snow physics in logical pixels, y pointing down. Knows nothing about Wayland or GL.

use crate::air::{Air, CELL};
use crate::settings::Settings;
use std::f32::consts::{PI, TAU};

/// Width of one drift column.
pub const COL: f32 = 3.0;
/// Loose snow piled above this share of the screen flows on instead of packing.
const TOWER: f32 = 0.15;
const GRAVITY: f32 = 1800.0;
const NEW_BALL: f32 = 12.0;
/// How far above the snow the mouse still reaches it. The very bottom of the screen belongs to the dock.
const REACH: f32 = 30.0;
/// How far the pointer moves before a press is more than a click.
const CLICK: f32 = 6.0;
/// Top speed of a ball dragged with others on top of it.
const SLIDE: f32 = 300.0;
const MAX_BALLS: usize = 40;
const THROW_SPEED: f32 = 400.0;
/// Seconds for each of the two stages in which the wind follows its setting.
const WIND_SECS: f32 = 1.5;
/// Side wind, px/s, at which the drifts lean over completely.
const LEAN: f32 = 250.0;
/// Wind that takes the hats off balls, and how much more wind than loose snow packed snow withstands.
const HATS_OFF: f32 = 180.0;
const PACKED: f32 = 1.8;
/// How much snow the wind can carry (Pomeroy & Gray), and over how many px it picks that much up.
const FLUX: f32 = 0.004;
const FETCH: f32 = 80.0;
/// Columns over which the snow in the air is averaged.
const BIN: usize = 16;
/// Gravity for blown grains, softer than for lumps: it makes hops about ten times as long as high.
const GRAIN_GRAVITY: f32 = 500.0;
/// The gust pattern repeats after this many px, so that its offset can wrap around.
const GUSTS: f32 = 3600.0;
/// Share of the screen height, from the bottom, where the air is computed.
const AIR: f32 = 0.6;
/// How high above the snow its surface wind is measured, and what share of the wind blows there over open ground.
const PROBE: f32 = 1.75 * CELL;
const OPEN: f32 = 0.5;
/// Height up to which the snow arriving from beyond the screen is densest.
const DENSE: f32 = 8.0;
/// Depth of the layer of hopping grains: 10 cm in nature, next to a snowman.
const HOPS: f32 = 12.0;
/// Grains smaller than this are dust: the air carries it across hollows and around balls, past the viewer.
const DUST: f32 = 0.7;
/// How hard the wind pushes a flying ball: px/s² per px/s of wind for a radius of 1 px.
const BALL_PUSH: f32 = 36.0;
/// Side wind per pixel of radius that a ball lying on the snow withstands.
const BALL_HOLD: f32 = 12.0;
/// How fast a ball that lies still comes up with the snow around it, px/s. Falling snow is no faster, a drift buries it.
const EMERGE: f32 = 0.3;
/// Thickest hat of snow on a ball, as a share of its radius.
const HAT: f32 = 0.2;
/// How fast loose snow spreads, px²/s.
const SPREAD: f32 = 2000.0;

/// From 0 to 1.
pub fn random(rng: &mut u32) -> f32 {
    *rng ^= *rng << 13;
    *rng ^= *rng >> 17;
    *rng ^= *rng << 5;
    (*rng >> 8) as f32 / (1 << 24) as f32
}

pub struct Flake {
    pub x: f32,
    pub y: f32,
    vx: f32,
    vy: f32,
    pub r: f32,
    phase: f32,
}

pub struct Ball {
    id: u32,
    pub x: f32,
    pub y: f32,
    vx: f32,
    vy: f32,
    pub r: f32,
    pub rot: f32,
    /// Thickness of the snow that has settled on top, and `rot` when it began to.
    hat: f32,
    hat_rot: f32,
    /// The ball this one is stacked on, and its sideways offset there.
    on: Option<(u32, f32)>,
    grounded: bool,
    thrown: bool,
}

impl Ball {
    /// How close to the centre the mouse takes hold.
    fn grip(&self) -> f32 {
        (self.r + 4.0).max(18.0)
    }

    /// Height of the centre and radius of the circle whose top shows above the ball as its hat.
    pub fn hat_circle(&self) -> (f32, f32) {
        let r = self.r * 0.93;
        (self.y - self.r - self.hat + r, r)
    }

    /// The area between the ball and its hat's circle, near enough.
    fn hat_area(&self) -> f32 {
        self.hat * self.r * 1.5
    }
}

pub struct Chunk {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub r: f32,
    area: f32,
    /// What the mouse and flying balls have added to the air around a blown grain.
    stir: (f32, f32),
}

/// The most snow that wind `u` keeps moving over a surface that gives way at `hold`.
fn capacity(u: f32, hold: f32, amount: f32) -> f32 {
    if u.abs() > hold { amount * FLUX * hold / u.abs() * (u * u - hold * hold) } else { 0.0 }
}

/// What stirs the air: position, wind, reach, and how hard it parts the snow.
type Stir = (f32, f32, f32, f32, f32, f32);

/// How snow at `x`, `y` that the air has already stirred to `vx`, `vy` moves on.
fn stirred(x: f32, y: f32, (mut vx, mut vy): (f32, f32), stirs: &[Stir], dt: f32) -> (f32, f32) {
    for &(sx, sy, wx, wy, reach, part) in stirs {
        let (dx, dy, speed) = (x - sx, y - sy, wx.hypot(wy));
        let dist = dx.hypot(dy).max(1.0);
        let near = (-dist * dist / (2.0 * reach * reach)).exp();
        let k = near * (dt * 12.0).min(1.0) * (speed / 100.0).min(1.0);
        vx += (wx + dx / dist * speed * part - vx) * k;
        vy += (wy + dy / dist * speed * part - vy) * k;
    }
    let calm = (-1.3 * dt).exp();
    (vx * calm, vy * calm)
}

struct Held {
    id: u32,
    from: (f32, f32),
    /// Sideways offset of the ball's centre from where it was grabbed.
    off: f32,
    x: f32,
    y: f32,
    last: (f32, f32),
    vx: f32,
    vy: f32,
}

pub struct Sim {
    pub settings: Settings,
    pub w: f32,
    pub h: f32,
    /// Height of the snow in every column.
    pub drift: Vec<f32>,
    /// The part of `drift` that is still loose and flows.
    loose: Vec<f32>,
    pub flakes: Vec<Flake>,
    pub balls: Vec<Ball>,
    pub chunks: Vec<Chunk>,
    /// Snow the wind has lifted off the drifts.
    pub spray: Vec<Chunk>,
    /// The side wind right now, and the value it is heading for.
    wind: f32,
    next_wind: f32,
    air: Air,
    /// How far the wind has carried its gusts.
    blown: f32,
    /// Full height of every column as a share of the highest possible one.
    cap: Vec<f32>,
    held: Option<Held>,
    cursor: Option<(f32, f32)>,
    t: f32,
    rng: u32,
    next_id: u32,
}

impl Sim {
    pub fn new(w: f32, h: f32, seed: u32) -> Self {
        let mut s = Sim {
            settings: Settings::default(),
            w,
            h,
            drift: vec![],
            loose: vec![],
            flakes: vec![],
            balls: vec![],
            chunks: vec![],
            spray: vec![],
            wind: 0.0,
            next_wind: 0.0,
            air: Air::new(w, h * AIR),
            blown: 0.0,
            cap: vec![],
            held: None,
            cursor: None,
            t: 0.0,
            rng: seed | 1,
            next_id: 0,
        };
        // Uneven full height, so the snow piles up in hills instead of a flat slab.
        let waves = [(1.3, 0.5), (3.1, 0.3), (7.7, 0.2)].map(|(f, a)| (f, a, s.rand(0.0, TAU)));
        s.cap = (0..=(w / COL) as usize)
            .map(|i| {
                let x = i as f32 * COL / w * TAU;
                let n: f32 = waves.iter().map(|(f, a, p)| a * (x * f + p).sin()).sum();
                0.62 + 0.38 * n
            })
            .collect();
        s.drift = vec![0.0; s.cap.len()];
        s.loose = s.drift.clone();
        s.fill_air();
        s
    }

    pub fn apply(&mut self, settings: Settings) {
        let before = self.max_drift();
        self.settings = settings;
        // Lower drifts keep their shape; higher ones have to grow first.
        if self.max_drift() < before {
            let k = self.max_drift() / before;
            let hats = self.balls.iter_mut().map(|b| &mut b.hat);
            self.drift.iter_mut().chain(&mut self.loose).chain(hats).for_each(|v| *v *= k);
        }
        self.fill_air();
    }

    fn max_drift(&self) -> f32 {
        if self.settings.drifts { self.h * self.settings.max_drift } else { 0.0 }
    }

    /// Add or remove flakes until there are as many as the snowfall asks for.
    fn fill_air(&mut self) {
        let (w, h) = (self.w, self.h);
        let n = (w * h / 2500.0 * self.settings.snowfall) as usize;
        self.flakes.truncate(n);
        for i in self.flakes.len()..n {
            // Three depth layers: many far small ones, few near large ones.
            let r = match i % 6 {
                0 => self.rand(2.6, 3.6),
                1 | 2 => self.rand(1.6, 2.2),
                _ => self.rand(0.8, 1.3),
            };
            let (x, y, phase) = (self.rand(0.0, w), self.rand(-h, h), self.rand(0.0, TAU));
            self.flakes.push(Flake { x, y, vx: 0.0, vy: 0.0, r, phase });
        }
    }

    fn rand(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * random(&mut self.rng)
    }

    fn col(&self, x: f32) -> usize {
        ((x / COL).max(0.0) as usize).min(self.drift.len() - 1)
    }

    /// Where the centre of a resting ball sits: slightly sunk into the snow.
    fn rest_y(&self, x: f32, r: f32) -> f32 {
        let under = &self.drift[self.col(x - r * 0.5)..=self.col(x + r * 0.5)];
        self.h - under.iter().sum::<f32>() / under.len() as f32 - r * 0.8
    }

    fn ball(&self, id: u32) -> Option<&Ball> {
        self.balls.iter().find(|b| b.id == id)
    }

    fn rider(&self, id: u32) -> Option<&Ball> {
        self.balls.iter().find(|b| b.on.is_some_and(|(s, _)| s == id))
    }

    fn level(&self, b: &Ball) -> usize {
        b.on.and_then(|(s, _)| self.ball(s)).map_or(0, |s| 1 + self.level(s))
    }

    /// Complete stacks of three as (body, head).
    pub fn snowmen(&self) -> impl Iterator<Item = (&Ball, &Ball)> {
        self.balls.iter().filter(|b| self.level(b) == 2).filter_map(|head| Some((self.ball(head.on?.0)?, head)))
    }

    pub fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// Something moves fast enough to deserve the high frame rate.
    pub fn active(&self) -> bool {
        self.held.is_some()
            || !self.chunks.is_empty()
            || !self.spray.is_empty()
            || self.loose.iter().any(|l| *l > 0.5)
            || self.balls.iter().any(|b| !b.grounded && b.on.is_none())
    }

    /// Areas that take the mouse, as x, y, w, h. Rounded so they rarely change.
    pub fn solid_rects(&self) -> Vec<[i32; 4]> {
        let h = self.h as i32;
        let blocks = self.drift.chunks(8).enumerate().filter_map(|(i, c)| {
            let top = c.iter().cloned().fold(0.0, f32::max) as i32 / 4 * 4;
            let w = 8 * COL as i32;
            (top > 0).then_some([i as i32 * w, h - top - REACH as i32, w, top + REACH as i32])
        });
        let balls = self.balls.iter().map(|b| {
            let r = b.grip() as i32;
            [b.x as i32 / 4 * 4 - r, b.y as i32 / 4 * 4 - r, 2 * r, 2 * r]
        });
        blocks.chain(balls).collect()
    }

    pub fn press(&mut self, x: f32, y: f32) {
        let hit = self.balls.iter_mut().rev().find(|b| (b.x - x).hypot(b.y - y) < b.grip());
        let (id, off) = if let Some(b) = hit {
            b.thrown = false;
            (b.id, b.x - x)
        } else {
            let snow = self.drift[self.col(x)];
            if self.balls.len() >= MAX_BALLS || snow < 3.0 || y < self.h - snow - REACH {
                return;
            }
            let r = self.scoop(x);
            self.next_id += 1;
            let ball = Ball {
                id: self.next_id,
                x,
                y,
                vx: 0.0,
                vy: 0.0,
                r,
                rot: 0.0,
                hat: 0.0,
                hat_rot: 0.0,
                on: None,
                grounded: true,
                thrown: false,
            };
            self.balls.push(ball);
            (self.next_id, 0.0)
        };
        self.held = Some(Held { id, from: (x, y), off, x, y, last: (x, y), vx: 0.0, vy: 0.0 });
    }

    /// Take a handful of snow out of the drift; returns the radius of the ball it makes.
    fn scoop(&mut self, x: f32) -> f32 {
        const HALF: f32 = 24.0;
        let deepest = PI * NEW_BALL * NEW_BALL / (HALF * 4.0 / 3.0);
        let mut area = 0.0;
        for c in self.col(x - HALF)..=self.col(x + HALF) {
            let off = (c as f32 * COL - x) / HALF;
            let depth = (deepest * (1.0 - off * off).max(0.0)).min(self.drift[c]);
            self.drift[c] -= depth;
            area += depth * COL;
        }
        (area / PI).sqrt().min(NEW_BALL)
    }

    pub fn drag(&mut self, x: f32, y: f32) {
        if let Some(held) = &mut self.held {
            (held.x, held.y) = (x, y);
            // A ball leaves its stack once it is really pulled, not on a click.
            if (x - held.from.0).hypot(y - held.from.1) >= CLICK
                && let Some(b) = self.balls.iter_mut().find(|b| b.id == held.id)
            {
                b.on = None;
            }
        }
    }

    pub fn release(&mut self) {
        let Some(held) = self.held.take() else { return };
        let Some(i) = self.balls.iter().position(|b| b.id == held.id) else { return };
        let speed = held.vx.hypot(held.vy);
        let stacked = self.balls[i].on.is_some() || self.rider(held.id).is_some();
        let b = &mut self.balls[i];
        // A ball let go while rolling stays put; a throw needs a lift or a flick upwards.
        if !stacked && speed > THROW_SPEED && (!b.grounded || held.vy < -THROW_SPEED / 2.0) {
            let k = (1800.0 / speed).min(1.0);
            (b.vx, b.vy) = (held.vx * k, held.vy * k);
            (b.thrown, b.grounded) = (true, false);
        } else {
            (b.vx, b.vy) = (0.0, 0.0);
            // A plain click puts its handful back instead of leaving litter.
            if !stacked && b.r <= NEW_BALL && (held.x - held.from.0).hypot(held.y - held.from.1) < CLICK {
                let b = self.balls.remove(i);
                self.deposit(b.x, PI * b.r * b.r + b.hat_area());
            }
        }
    }

    /// Snow that fell during `secs`, whether or not anybody was drawing it.
    pub fn grow(&mut self, secs: f32) {
        let fallen = secs * self.settings.snowfall / (self.settings.fill_minutes * 60.0);
        let k = -(-fallen).exp_m1();
        for i in 0..self.drift.len() {
            self.drift[i] += (self.full(i) - self.drift[i]).max(0.0) * k;
        }
        // As thick a layer as falls on bare ground.
        let layer = self.max_drift() * fallen;
        for i in 0..self.balls.len() {
            if self.keeps_hat(&self.balls[i]) {
                let b = &mut self.balls[i];
                b.hat = (b.hat + layer).min(b.r * HAT);
            }
        }
    }

    /// Snow stays on a ball that lies still, with nothing on top, in a wind too weak to lift it.
    fn keeps_hat(&self, b: &Ball) -> bool {
        let in_hand = b.on.is_none() && self.held.as_ref().is_some_and(|h| h.id == b.id);
        (b.grounded || b.on.is_some())
            && !in_hand
            && (b.rot - b.hat_rot).abs() < 0.1
            && self.wind.abs() < HATS_OFF
            && self.rider(b.id).is_none()
    }

    /// Hats that have lost their hold crumble and fall.
    fn drop_hats(&mut self) {
        for i in 0..self.balls.len() {
            if self.keeps_hat(&self.balls[i]) {
                continue;
            }
            let b = &mut self.balls[i];
            let (x, y, r, hat, area) = (b.x, b.y, b.r, b.hat, b.hat_area());
            (b.hat, b.hat_rot) = (0.0, b.rot);
            let n = (area / 6.0) as usize;
            for _ in 0..n {
                let (dx, up, size) = (self.rand(-0.75, 0.75), self.rand(0.0, hat), self.rand(0.8, 2.4));
                let (vx, vy) = (self.rand(-20.0, 20.0), self.rand(-60.0, 40.0));
                self.chunks.push(Chunk {
                    x: x + dx * r,
                    y: y - r * (1.0 - dx * dx).sqrt() - up * (1.0 - dx * dx),
                    vx: dx * 60.0 + vx,
                    vy,
                    r: size,
                    area: area / n as f32,
                    stir: (0.0, 0.0),
                });
            }
        }
    }

    /// Whether a flake at this point has landed on a ball or on its hat.
    fn on_ball(&self, x: f32, y: f32) -> bool {
        let held = self.held.as_ref().map(|h| h.id);
        self.balls.iter().filter(|b| (b.grounded || b.on.is_some()) && Some(b.id) != held).any(|b| {
            let (hat_y, hat_r) = b.hat_circle();
            (b.x - x).hypot(b.y - y) < b.r || (b.x - x).hypot(hat_y - y) < hat_r
        })
    }

    /// The height a column grows to: in wind less on the side it comes from, more where it blows to.
    fn full(&self, i: usize) -> f32 {
        let max = self.max_drift();
        // Hills stretched any higher would be too steep to hold and end in sharp peaks.
        let hills = max.min(self.h * TOWER);
        let calm = max - hills * (1.0 - self.cap[i]);
        let side = 2.0 * i as f32 / (self.drift.len() - 1) as f32 - 1.0;
        let lean = side * (self.wind / LEAN).clamp(-1.0, 1.0);
        if lean < 0.0 { calm * (1.0 + 0.85 * lean) } else { calm + (max - calm) * lean }
    }

    /// `cursor` is the global pointer, which makes wind even over windows.
    pub fn step(&mut self, dt: f32, cursor: Option<(f32, f32)>) {
        self.t += dt;
        // Two stages, so that the wind neither starts nor stops with a jolt.
        let k = -(-dt / WIND_SECS).exp_m1();
        self.next_wind += (self.settings.wind - self.next_wind) * k;
        self.wind += (self.next_wind - self.wind) * k;
        let stirs = self.stirs(dt, cursor);
        self.step_flakes(dt, &stirs);
        if let Some(h) = &mut self.held {
            let v = |now: f32, last: f32| (now - last) / dt.max(0.001);
            // The pointer stops dead at the screen edge, but the hand behind it does not.
            let out_x = (h.x < 2.0 && h.vx < 0.0) || (h.x > self.w - 2.0 && h.vx > 0.0);
            let out_y = h.y < 2.0 && h.vy < 0.0;
            h.vx += (v(h.x, h.last.0) - h.vx) * if out_x { 0.05 } else { 0.4 };
            h.vy += (v(h.y, h.last.1) - h.vy) * if out_y { 0.05 } else { 0.4 };
            h.last = (h.x, h.y);
        }
        // Short steps, so that a fast snowball cannot jump through a head.
        let n = (dt * 120.0).ceil().max(1.0);
        for _ in 0..n as usize {
            self.step_balls(dt / n);
            self.step_chunks(dt / n);
            self.settle(dt / n);
        }
        self.drop_hats();
        // After the balls, so that none has moved into the grains by the time they are drawn.
        self.step_spray(dt, &stirs);
    }

    /// The mouse and the flying balls stir the air.
    fn stirs(&mut self, dt: f32, cursor: Option<(f32, f32)>) -> Vec<Stir> {
        let mut stirs = vec![];
        if let Some(((x, y), (px, py))) = cursor.zip(self.cursor) {
            let v = |d: f32| (d / dt.max(0.001)).clamp(-2500.0, 2500.0) * 0.35;
            stirs.push((x, y, v(x - px), v(y - py), 90.0, 0.0));
        }
        self.cursor = cursor;
        let held = self.held.as_ref().map(|h| h.id);
        let flying = self.balls.iter().filter(|b| !b.grounded && b.on.is_none() && Some(b.id) != held);
        if self.settings.ball_wind {
            stirs.extend(flying.map(|b| (b.x, b.y, b.vx * 0.5, b.vy * 0.5, 25.0 + b.r * 1.5, 0.6)));
        }
        stirs
    }

    fn step_flakes(&mut self, dt: f32, stirs: &[Stir]) {
        let (t, Settings { fall_speed, .. }) = (self.t, self.settings);
        for i in 0..self.flakes.len() {
            let [wind, rise] = self.wind_at(self.flakes[i].x, self.h - self.flakes[i].y);
            let f = &mut self.flakes[i];
            (f.vx, f.vy) = stirred(f.x, f.y, (f.vx, f.vy), stirs, dt);
            let gust = 16.0 * (0.13 * t).sin() + 12.0 * (0.37 * t + 1.0).sin() + 8.0 * (1.1 * t + f.x * 0.004).sin();
            let sway = 9.0 * (t * (0.8 + 0.1 * f.phase) + f.phase).sin();
            let light = 0.5 + 0.3 * f.r;
            f.x += ((wind + gust) * light + sway + f.vx) * dt;
            f.y = (f.y + ((16.0 + 23.0 * f.r) * fall_speed + f.vy - rise * light) * dt).max(-self.h);
            let x = (f.x + 10.0).rem_euclid(self.w + 20.0) - 10.0;
            if (x - f.x).abs() > 1.0 {
                // Another flake comes in on the far side, not the same one again.
                let y = self.rand(0.0, self.h);
                (self.flakes[i].x, self.flakes[i].y) = (x, y);
            }
            let (x, y) = (self.flakes[i].x, self.flakes[i].y);
            if y > self.h - self.drift[self.col(x)] || self.on_ball(x, y) {
                let x = self.rand(0.0, self.w);
                let f = &mut self.flakes[i];
                (f.x, f.y, f.vx, f.vy) = (x, -5.0, 0.0, 0.0);
            }
        }
    }

    fn step_balls(&mut self, dt: f32) {
        let (mut broken, mut gone) = (vec![], vec![]);
        for i in 0..self.balls.len() {
            let b = &self.balls[i];
            let (id, r) = (b.id, b.r);
            if let Some(h) = self.held.as_ref().filter(|h| h.id == id && b.on.is_none()) {
                if self.rider(id).is_some() {
                    // A loaded ball slides heavily; jerk it or lift it and the rest comes down.
                    let (lead, vx) = (h.x + h.off - b.x, h.vx);
                    if b.grounded && h.y > h.from.1 - REACH && lead.abs() < r + 40.0 {
                        let to = (b.x + lead.clamp(-SLIDE * dt, SLIDE * dt)).clamp(r, self.w - r);
                        self.roll(i, to, true);
                        self.balls[i].y = self.rest_y(to, r);
                        continue;
                    }
                    self.shed(id, vx);
                }
                let h = self.held.as_ref().unwrap();
                let (x, y) = (h.x.clamp(r, self.w - r), h.y);
                let rest = self.rest_y(x, r);
                let grounded = y > rest - REACH.max(r * 0.6);
                if grounded {
                    self.roll(i, x, true);
                }
                let rest = self.rest_y(x, self.balls[i].r);
                let b = &mut self.balls[i];
                (b.x, b.y, b.grounded) = (x, if grounded { rest } else { y }, grounded);
            } else if let Some((support, off)) = b.on {
                // Supports may move this step; the chain is at most two links long.
                match self.ball(support).map(|s| (s.x, s.y, s.r)) {
                    Some((x, y, sr)) => {
                        let b = &mut self.balls[i];
                        (b.x, b.y) = (x + off, y - (sr + r) * 0.82);
                    }
                    None => self.balls[i].on = None,
                }
            } else if b.grounded {
                let push = self.wind.abs() - r * BALL_HOLD;
                let mut highest = b.y - EMERGE * dt;
                if push > 0.0 && self.rider(id).is_none() {
                    highest = 0.0;
                    let to = b.x + self.wind.signum() * push * 0.5 * dt;
                    self.roll(i, to, false);
                    if to < -r || to > self.w + r {
                        gone.push(id);
                    }
                }
                let b = &self.balls[i];
                let rest = self.rest_y(b.x, r);
                self.balls[i].y = rest.max(highest);
            } else {
                self.fly(i, dt, &mut broken, &mut gone);
            }
        }
        self.push_apart(dt);
        self.balls.retain(|b| !gone.contains(&b.id));
        for id in broken {
            if let Some(i) = self.balls.iter().position(|b| b.id == id) {
                let ball = self.balls.remove(i);
                self.shatter(ball);
            }
        }
    }

    /// Everything stacked on ball `id` loses its footing and tumbles off, dragged a little along `vx`.
    fn shed(&mut self, id: u32, vx: f32) {
        let mut below = id;
        let mut side = if self.rand(-1.0, 1.0) < 0.0 { -1.0 } else { 1.0 };
        while let Some(i) = self.balls.iter().position(|b| b.on.is_some_and(|(s, _)| s == below)) {
            let kick = side * self.rand(70.0, 150.0);
            let b = &mut self.balls[i];
            b.on = None;
            (b.vx, b.vy) = (vx.clamp(-1800.0, 1800.0) * 0.2 + kick, -60.0);
            below = b.id;
            side = -side;
        }
    }

    /// Move a ball along the ground. A held one gathers the snow it rolls over.
    fn roll(&mut self, i: usize, to: f32, gather: bool) {
        if self.rider(self.balls[i].id).is_some() {
            // With others on top it can only slide.
            self.balls[i].x = to;
            return;
        }
        let max_r = self.h * 0.07;
        let dir = (to - self.balls[i].x).signum();
        let steps = ((to - self.balls[i].x).abs() / COL) as usize;
        for _ in 0..steps {
            let c = self.col(self.balls[i].x);
            let b = &mut self.balls[i];
            b.x += dir * COL;
            b.rot += dir * COL / b.r;
            if gather && b.r < max_r {
                // A wide, shallow bite per step keeps the trail smooth.
                let last = self.drift.len() - 1;
                let bite = &mut self.drift[c.saturating_sub(4)..=(c + 4).min(last)];
                let mut area = 0.0;
                for d in bite {
                    let depth = (*d * 0.5).min(1.0 + b.r * 0.15) / 9.0;
                    *d -= depth;
                    area += depth * COL;
                }
                b.r = (b.r * b.r + area / PI).sqrt();
            }
        }
        let b = &mut self.balls[i];
        b.rot += (to - b.x) / b.r;
        b.x = to;
    }

    fn fly(&mut self, i: usize, dt: f32, broken: &mut Vec<u32>, gone: &mut Vec<u32>) {
        let b = &mut self.balls[i];
        b.vy += GRAVITY * dt;
        b.vx += self.wind * BALL_PUSH / b.r * dt;
        b.x += b.vx * dt;
        b.y += b.vy * dt;
        b.rot += b.vx * dt / b.r;
        let (id, x, y, vx, vy, r, thrown) = (b.id, b.x, b.y, b.vx, b.vy, b.r, b.thrown);
        let held = self.held.as_ref().map(|h| h.id);

        // Off the side of the screen is gone for good.
        if x < -r || x > self.w + r {
            gone.push(id);
            return;
        }
        if thrown {
            let hit = self.balls.iter().position(|o| {
                o.id != id && Some(o.id) != held && (o.x - x).hypot(o.y - y) < (o.r + r) * 0.9
                    // Only on approach: a head flying off does not hit its own body.
                    && (o.x - x) * vx + (o.y - y) * vy > 0.0
                    // What has just tumbled off it is still in the air.
                    && (o.grounded || o.on.is_some())
            });
            if let Some(o) = hit {
                let o = &mut self.balls[o];
                if o.on.take().is_some() {
                    let k = 0.7 * (r / o.r).min(1.0);
                    (o.vx, o.vy) = (vx * k, vy.min(0.0) * k - 200.0);
                    (o.thrown, o.grounded) = (true, false);
                    let (id, vx) = (o.id, o.vx);
                    self.shed(id, vx);
                }
                broken.push(id);
                return;
            }
            if y > self.rest_y(x, r) {
                broken.push(id);
            }
            return;
        }

        let seat = self.balls.iter().find(|o| {
            o.id != id
                && Some(o.id) != held
                && (o.grounded || o.on.is_some())
                && r <= o.r
                && y < o.y
                && (x - o.x).abs() < o.r * 0.7
                && y > o.y - (o.r + r) * 0.82
                && self.level(o) < 2
                && self.rider(o.id).is_none()
                && self.rider(id).is_none()
        });
        if let Some(o) = seat {
            self.balls[i].on = Some((o.id, (x - o.x) * 0.2));
            return;
        }
        let rest = self.rest_y(x, r);
        let w = self.w;
        let b = &mut self.balls[i];
        b.x = x.clamp(r, w - r);
        if y >= rest {
            (b.y, b.vx, b.vy, b.grounded) = (rest, 0.0, 0.0, true);
            if vy > 300.0 {
                self.dent(x, r, vy);
            }
        }
    }

    /// Balls on the ground do not overlap: the smaller one gives way.
    fn push_apart(&mut self, dt: f32) {
        let held = self.held.as_ref().map(|h| h.id);
        for i in 0..self.balls.len() {
            for j in 0..self.balls.len() {
                let (a, b) = (&self.balls[i], &self.balls[j]);
                let gives_way = Some(a.id) != held && (Some(b.id) == held || (a.r, a.id) < (b.r, b.id));
                if i == j || !a.grounded || !b.grounded || !gives_way {
                    continue;
                }
                let overlap = (a.r + b.r) * 0.95 - (a.x - b.x).abs();
                if overlap > 0.0 {
                    let dir = if a.x < b.x { -1.0 } else { 1.0 };
                    let to = (a.x + dir * overlap.min(900.0 * dt)).clamp(a.r, self.w - a.r);
                    self.roll(i, to, false);
                    self.balls[i].y = self.rest_y(to, self.balls[i].r);
                }
            }
        }
    }

    /// A ball that drops into the snow splashes some of it out to both sides.
    fn dent(&mut self, x: f32, r: f32, speed: f32) {
        for c in self.col(x - r * 0.8)..=self.col(x + r * 0.8) {
            let off = (c as f32 * COL - x) / r;
            let depth = (self.drift[c] * 0.4).min(r * 0.25) * (1.0 - off * off).max(0.0);
            self.drift[c] -= depth;
            let (vx, vy, size) = (self.rand(0.1, 0.35), self.rand(0.15, 0.4), self.rand(1.0, 2.5));
            self.chunks.push(Chunk {
                x: x + off.signum() * r,
                y: self.h - self.drift[c] - depth - 1.0,
                vx: off.signum() * speed * vx,
                vy: -speed * vy,
                r: size,
                area: depth * COL,
                stir: (0.0, 0.0),
            });
        }
    }

    /// Break a ball into a few lumps and a lot of powder; the powder carries less snow.
    fn shatter(&mut self, b: Ball) {
        let n = (b.r * 2.5).clamp(14.0, 130.0) as usize;
        let sizes: Vec<f32> = (0..n).map(|_| 1.0 + b.r * 0.2 * self.rand(0.0, 1.0).powi(3)).collect();
        let total: f32 = sizes.iter().map(|r| r * r).sum();
        let burst = 60.0 + b.r * 2.0 + b.vx.hypot(b.vy).min(1500.0) * 0.16;
        for r in sizes {
            let (a, d) = (self.rand(0.0, TAU), self.rand(0.0, 1.0).sqrt());
            let (dx, dy) = (a.cos() * d, a.sin() * d);
            self.chunks.push(Chunk {
                x: b.x + dx * b.r,
                y: b.y + dy * b.r,
                // Outwards from the centre, on along the flight, and up off the ground.
                vx: b.vx * 0.3 + dx * burst,
                vy: dy * burst - b.vy.abs() * 0.12 - burst * 0.4,
                r,
                area: PI * b.r * b.r * r * r / total,
                stir: (0.0, 0.0),
            });
        }
    }

    fn step_chunks(&mut self, dt: f32) {
        let mut i = 0;
        while i < self.chunks.len() {
            let c = &mut self.chunks[i];
            // Air holds powder back much more than lumps.
            let drag = (-4.0 / c.r * dt).exp();
            c.vx = self.wind + (c.vx - self.wind) * drag;
            c.vy = c.vy * drag + GRAVITY * dt;
            c.x += c.vx * dt;
            c.y += c.vy * dt;
            let (x, y) = (c.x, c.y);
            if x < 0.0 || x > self.w {
                self.chunks.swap_remove(i);
            } else if y > self.h - self.drift[self.col(x)] {
                let area = self.chunks.swap_remove(i).area;
                self.deposit(x, area);
            } else {
                i += 1;
            }
        }
    }

    /// Wind at `x` and a height above the bottom: to the right and up, px/s.
    fn wind_at(&self, x: f32, height: f32) -> [f32; 2] {
        let [along, up] = self.air.at(if self.wind < 0.0 { self.w - x } else { x }, height);
        [along * self.wind, up * self.wind.abs()]
    }

    /// The air flows around everything that lies still.
    fn move_air(&mut self, dt: f32) {
        let Sim { air, drift, balls, rng, .. } = self;
        let (w, h, wind) = (self.w, self.h, self.wind);
        air.shape(|along, up| {
            let x = if wind < 0.0 { w - along } else { along };
            up < drift[((x / COL).max(0.0) as usize).min(drift.len() - 1)]
                || balls.iter().any(|b| (b.grounded || b.on.is_some()) && (b.x - x).hypot(h - b.y - up) < b.r)
        });
        air.blow(wind.abs() * dt, rng);
    }

    /// Gusts travel with the wind.
    fn gust(&self, x: f32) -> f32 {
        let (x, t) = ((x - self.blown) * TAU / GUSTS, self.t);
        let wave = 0.15 * (5.0 * x + 0.5 * t).sin() + 0.1 * (13.0 * x - 0.8 * t).sin() + 0.07 * (31.0 * x + 1.3 * t).sin();
        1.0 + self.settings.spray_gusts * wave
    }

    /// Updraughts and downdraughts, too small for the lattice, travel with the wind: snow rises in puffs.
    /// Grains of different size `r` part a little, or they would move in sheets.
    /// Downdraughts are half as strong, for looks: the dust flies on past the crests.
    fn eddy(&self, x: f32, above: f32, r: f32) -> f32 {
        let (x, t) = ((x - self.blown) * TAU / GUSTS, self.t);
        let Settings { spray_lift, spray_height, spray_clumps, .. } = self.settings;
        let common = (17.0 * x + 1.1 * t + 0.015 * above).sin();
        let own = 0.6 * (11.0 * x - 0.7 * t + 40.0 * r).sin() + 0.4 * (29.0 * x + 1.3 * t + 90.0 * r).sin();
        let wave = own + (common - own) * spray_clumps;
        self.wind.abs() * spray_lift * (above / 4.0).min(1.0) * (-above / spray_height).exp() * wave.max(wave * 0.5)
    }

    /// Radius and area of a grain: mostly fine ones, the mean area is 1.6.
    fn grain(&mut self) -> (f32, f32) {
        let r = 0.5 + self.rand(0.0, 1.0).powi(2);
        (r, 2.0 * r * r)
    }

    /// The wind every column of snow feels, as if it stood in the open.
    fn surface_wind(&self) -> Vec<f32> {
        let column = |i: usize| {
            let x = i as f32 * COL;
            let u = self.wind_at(x, self.drift[i] + PROBE)[0] / OPEN / self.wind.abs().max(1.0);
            // Friction velocity from the wind above the surface (Werner & Wengle), relative to open ground.
            let drag = u.abs().powf(0.875).copysign(u);
            // Drifts have a profile of balance: a hollow below it slows the wind and fills up.
            let excess = (self.drift[i] - self.full(i)) / (0.4 * self.max_drift()).max(1.0);
            self.wind.abs() * drag.clamp(-1.8, 1.8) * (1.0 + excess).clamp(0.3, 1.2) * self.gust(x)
        };
        (0..self.drift.len()).map(column).collect()
    }

    /// Surface wind that column `c` withstands: fresh snow gives way sooner.
    fn hold(&self, c: usize) -> f32 {
        self.settings.spray_start * (PACKED - (PACKED - 1.0) * self.loose[c].clamp(0.0, 1.0))
    }

    /// Strong wind tears grains off the drifts. They hop along the surface and knock out others;
    /// eddies keep the finest in the air, and in shelter they all come to rest.
    fn step_spray(&mut self, dt: f32, stirs: &[Stir]) {
        self.blown = (self.blown + self.wind * dt).rem_euclid(GUSTS);
        // Crests, gusts and balance together do not speed the wind up more than this.
        if self.spray.is_empty() && self.wind.abs() * 3.0 < self.settings.spray_start {
            return;
        }
        let Settings { spray_amount, spray_hop, spray_height, spray_fall, spray_sail, .. } = self.settings;
        self.move_air(dt);
        let ground = self.surface_wind();
        let mut flux = vec![0.0; self.drift.len() / BIN + 1];
        for g in &self.spray {
            let c = self.col(g.x);
            // The capacity is that of the hopping layer, dust above it does not count.
            if self.h - g.y - self.drift[c] < HOPS {
                flux[c / BIN] += g.area * g.vx.abs() / (BIN as f32 * COL);
            }
        }

        let mut i = 0;
        while i < self.spray.len() {
            let (x, height) = (self.spray[i].x, self.h - self.spray[i].y);
            let c = self.col(x);
            let above = (height - self.drift[c]).max(0.0);
            // Closer to the snow than the lattice can see, the wind falls off with the logarithm of the height.
            let friction = ((1.0 + above / 2.0).ln() / (1.0 + PROBE / 2.0).ln()).min(1.0) * self.gust(x);
            let [wind, rise] = self.wind_at(x, height.max(self.drift[c] + PROBE)).map(|v| v * friction);
            let dust = self.spray[i].r < DUST;
            let rise = rise + self.eddy(x, above, self.spray[i].r);
            // The dead air behind a crest would drop the snow in a column.
            let sail = if dust { spray_sail * self.wind * (above / spray_height).min(1.0) } else { wind };
            let wind = if self.wind < 0.0 { wind.min(sail) } else { wind.max(sail) };
            let g = &mut self.spray[i];
            // The finer the grain, the closer it follows the air and the slower it sinks (Stokes).
            let lag = 0.2 * g.r * g.r;
            let k = -(-dt / lag).exp_m1();
            g.stir = stirred(g.x, g.y, g.stir, stirs, dt);
            g.vx += (wind + g.stir.0 - g.vx) * k;
            g.vy += (GRAIN_GRAVITY * spray_fall * lag - rise + g.stir.1 - g.vy) * k;
            g.x += g.vx * dt;
            g.y += g.vy * dt;
            for b in self.balls.iter().filter(|_| !dust) {
                // At the foot of a ball grains stop in front of it, not under the snow it stands in.
                let (dx, dy) = (g.x - b.x, g.y.min(self.h - self.drift[c] - 1.0) - b.y);
                let dist = dx.hypot(dy).max(0.01);
                if dist < b.r {
                    let (nx, ny) = (dx / dist, dy / dist);
                    if dy > 0.0 {
                        g.x = b.x + (b.r * b.r - dy * dy).sqrt().copysign(dx);
                    } else {
                        (g.x, g.y) = (b.x + nx * b.r, b.y + ny * b.r);
                    }
                    let into = (g.vx * nx + g.vy * ny).min(0.0) * 1.3;
                    (g.vx, g.vy) = (g.vx - into * nx, g.vy - into * ny);
                }
            }
            let (x, y) = (g.x, g.y);
            if x < 0.0 || x > self.w {
                self.spray.swap_remove(i);
                continue;
            }
            let c = self.col(x);
            if y > self.h - self.drift[c] {
                let u = ground[c];
                // Impacts keep snow moving in a wind too weak to lift it.
                let (now, most) = (flux[c / BIN], capacity(u, 0.8 * self.hold(c), spray_amount));
                if self.rand(0.0, 1.0) >= 0.9 * (most / now.max(0.001)).min(1.0) {
                    let area = self.spray.swap_remove(i).area;
                    self.deposit(x, area);
                    continue;
                }
                let up = self.rand(0.1, 0.3) * spray_hop * u.abs();
                let g = &mut self.spray[i];
                (g.y, g.vx, g.vy) = (self.h - self.drift[c] - 1.0, g.vx * 0.7, -up);
                if now < most && self.rand(0.0, 1.0) < 0.15 {
                    self.lift(c, u * 0.6);
                }
            }
            i += 1;
        }

        for c in 0..self.drift.len() {
            let lack = capacity(ground[c], self.hold(c), spray_amount) - flux[c / BIN];
            // The mean area of a grain is 1.6.
            if lack > 0.0 && self.rand(0.0, 1.0) < lack / FETCH * COL * dt / 1.6 {
                self.lift(c, ground[c]);
            }
        }

        // Beyond the edge the snow lies as it does at the edge, and as much of it arrives as the wind can carry.
        let edge = if self.wind > 0.0 { 0 } else { self.drift.len() - 1 };
        if self.drift[edge] >= 3.0 {
            let n = capacity(self.wind * self.gust(edge as f32 * COL), self.hold(edge), spray_amount) * dt / 1.6 + self.rand(0.0, 1.0);
            for _ in 0..n as usize {
                // Even near the ground, then thinner with the square of the height (Rouse profile).
                let share = 2.0 * self.rand(0.0, 0.98);
                let height = self.drift[edge] + 1.0 + DENSE * if share < 1.0 { share } else { 1.0 / (2.0 - share) };
                let (r, area) = self.grain();
                self.spray.push(Chunk { x: edge as f32 * COL, y: self.h - height, vx: self.wind * 0.5, vy: 0.0, r, area, stir: (0.0, 0.0) });
            }
        }
    }

    /// Wind `u` takes one grain off column `c`.
    fn lift(&mut self, c: usize, u: f32) {
        let x = (c as f32 + self.rand(0.0, 1.0)) * COL;
        let y = self.h - self.drift[c] - 1.0;
        if self.drift[c] < 3.0 || self.balls.iter().any(|b| (b.x - x).hypot(b.y - y) < b.r) {
            return;
        }
        let ((r, area), up) = (self.grain(), self.rand(0.1, 0.3) * self.settings.spray_hop * u.abs());
        let area = self.scour(c, area);
        self.spray.push(Chunk { x, y, vx: u * 0.3, vy: -up, r, area, stir: (0.0, 0.0) });
    }

    /// Take `area` of snow off around column `c`; returns how much there really was.
    fn scour(&mut self, c: usize, area: f32) -> f32 {
        // A wide, shallow bite keeps the surface smooth.
        let (lo, hi) = (c.saturating_sub(8), (c + 8).min(self.drift.len() - 1));
        let each = area / COL / (hi - lo + 1) as f32;
        let mut taken = 0.0;
        for i in lo..=hi {
            let depth = each.min(self.drift[i]);
            self.drift[i] -= depth;
            self.loose[i] = self.loose[i].min(self.drift[i]);
            taken += depth * COL;
        }
        taken
    }

    fn deposit(&mut self, x: f32, area: f32) {
        if !self.settings.drifts {
            return;
        }
        let c = self.col(x);
        let (lo, hi) = (c.saturating_sub(2), (c + 2).min(self.drift.len() - 1));
        let add = area / COL / (hi - lo + 1) as f32;
        for i in lo..=hi {
            self.drift[i] += add;
            self.loose[i] += add;
        }
    }

    /// Loose snow flows downhill, the thicker the faster, until it packs.
    /// The middle of a heap is the thickest and packs last, which rounds its top.
    fn settle(&mut self, dt: f32) {
        const STEEPEST: f32 = COL * 0.42;
        const THICK: f32 = 3.0;
        // Slopes steeper than packed snow can hold break loose.
        for i in 1..self.drift.len() {
            let d = self.drift[i - 1] - self.drift[i];
            let high = if d > 0.0 { i - 1 } else { i };
            self.loose[high] = self.loose[high].max(d.abs() - STEEPEST);
        }
        if self.loose.iter().all(|l| *l < 0.01) {
            return;
        }
        let rate = SPREAD * self.settings.flow * dt / (COL * COL);
        let passes = (rate / 0.25).ceil();
        for _ in 0..passes as usize {
            let flow: Vec<f32> = (1..self.drift.len())
                .map(|i| {
                    let d = self.drift[i - 1] - self.drift[i];
                    let loose = self.loose[if d > 0.0 { i - 1 } else { i }].max(0.0);
                    // Never more than half: the other side may take the rest.
                    (d.abs() * rate / passes * (loose / THICK).min(1.0)).min(loose / 2.0) * d.signum()
                })
                .collect();
            for (i, f) in flow.into_iter().enumerate() {
                for v in [&mut self.drift, &mut self.loose] {
                    v[i] -= f;
                    v[i + 1] += f;
                }
            }
        }
        // Low drifts must not lower this: snow with nowhere to flow would never come to rest.
        let tower = self.max_drift().max(self.h * TOWER);
        for (l, d) in self.loose.iter_mut().zip(&self.drift) {
            // Above the limit it keeps flowing until it is not.
            if *d < tower {
                *l = (*l - self.settings.pack * dt).clamp(0.0, d.max(0.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn snowy() -> Sim {
        let mut s = Sim::new(1440.0, 960.0, 7);
        s.grow(3600.0);
        s
    }

    fn run(s: &mut Sim, secs: f32) {
        for _ in 0..(secs / DT) as usize {
            s.step(DT, None);
        }
    }

    /// Roll a ball from x0 to x1 along the ground and let it go gently.
    fn roll(s: &mut Sim, x0: f32, x1: f32) {
        s.press(x0, s.h - 2.0);
        for i in 0..=60 {
            s.drag(x0 + (x1 - x0) * i as f32 / 60.0, s.h);
            s.step(DT, None);
        }
        run(s, 0.3);
        s.release();
    }

    fn put(s: &mut Sim, r: f32, x: f32, y: f32) -> u32 {
        s.next_id += 1;
        let id = s.next_id;
        s.balls.push(Ball { id, x, y, vx: 0.0, vy: 0.0, r, rot: 0.0, hat: 0.0, hat_rot: 0.0, on: None, grounded: false, thrown: false });
        id
    }

    fn snowman(s: &mut Sim) -> [u32; 3] {
        [50.0, 36.0, 24.0].map(|r| {
            let id = put(s, r, 700.0, 300.0);
            run(s, 1.5);
            id
        })
    }

    #[test]
    fn drifts_grow_but_stay_below_the_limit() {
        let mut s = Sim::new(1440.0, 960.0, 7);
        s.grow(5.0);
        run(&mut s, 1.0);
        let early: f32 = s.drift.iter().sum();
        s.grow(1e6);
        run(&mut s, 1.0);
        assert!(early > 0.0 && s.drift.iter().sum::<f32>() > early);
        assert!(s.drift.iter().all(|d| *d >= 0.0 && *d <= s.max_drift()));
    }

    #[test]
    fn lower_drifts_shrink_and_forbidden_ones_never_come_back() {
        let mut s = snowy();
        s.apply(Settings { max_drift: 0.05, ..Settings::default() });
        assert!(s.drift.iter().all(|d| *d > 0.0 && *d <= 48.0));
        s.apply(Settings { drifts: false, ..Settings::default() });
        s.grow(3600.0);
        put(&mut s, 40.0, 700.0, 800.0);
        s.balls[0].thrown = true;
        run(&mut s, 5.0);
        assert!(s.balls.is_empty() && s.chunks.is_empty() && !s.active());
        assert!(s.drift.iter().all(|d| *d == 0.0));
    }

    #[test]
    fn deep_snow_has_the_same_hills() {
        let (mut low, mut deep) = (snowy(), Sim::new(1440.0, 960.0, 7));
        deep.apply(Settings { max_drift: 0.4, ..Settings::default() });
        deep.grow(3600.0 * 10.0);
        low.grow(3600.0 * 10.0);
        assert!(deep.drift.iter().zip(&low.drift).all(|(d, l)| (d - l - 960.0 * 0.25).abs() < 1.0));
    }

    #[test]
    fn snowfall_and_wind_follow_the_settings() {
        let mut s = snowy();
        let n = s.flakes.len();
        s.apply(Settings { snowfall: 2.0, wind: -200.0, ..Settings::default() });
        assert!(s.flakes.len().abs_diff(2 * n) <= 1);
        // Far from the edges, so that nothing wraps around; even the smallest flakes go left.
        let inside: Vec<_> = (0..s.flakes.len()).filter(|i| s.flakes[*i].x > 500.0 && s.flakes[*i].y < 0.0).collect();
        s.wind = -200.0;
        let before: Vec<f32> = inside.iter().map(|i| s.flakes[*i].x).collect();
        run(&mut s, 0.5);
        assert!(!inside.is_empty() && inside.iter().zip(before).all(|(i, x)| s.flakes[*i].x < x - 30.0));
        s.apply(Settings { snowfall: 0.0, ..Settings::default() });
        assert!(s.flakes.is_empty());
        let before = s.drift.clone();
        s.grow(3600.0);
        assert_eq!(s.drift, before);
    }

    #[test]
    fn a_flake_blown_off_does_not_come_back_at_the_same_height() {
        let mut s = windy(300.0);
        let mut same = 0;
        let mut back = 0;
        for _ in 0..120 {
            let before: Vec<_> = s.flakes.iter().map(|f| (f.x, f.y)).collect();
            s.step(DT, None);
            for (f, (x, y)) in s.flakes.iter().zip(before) {
                if x > s.w - 40.0 && f.x < 40.0 && f.y > 0.0 {
                    back += 1;
                    same += ((f.y - y).abs() < 10.0) as i32;
                }
            }
        }
        assert!(back > 20 && same * 5 < back, "{same} of {back}");
    }

    /// The thresholds in the tests are for these values; the defaults are chosen by eye.
    fn windy(wind: f32) -> Sim {
        let mut s = snowy();
        s.apply(Settings {
            wind,
            spray_hop: 1.0,
            spray_lift: 0.8,
            spray_height: 60.0,
            spray_clumps: 0.1,
            spray_gusts: 1.0,
            spray_fall: 1.0,
            ..Settings::default()
        });
        (s.wind, s.next_wind) = (wind, wind);
        s
    }

    #[test]
    fn wind_rises_and_falls_smoothly() {
        let mut s = snowy();
        s.apply(Settings { wind: 300.0, ..Settings::default() });
        let mut fastest: f32 = 0.0;
        for _ in 0..(10.0 / DT) as usize {
            let before = s.wind;
            s.step(DT, None);
            fastest = fastest.max((s.wind - before) / DT);
        }
        assert!(s.wind > 290.0 && fastest < 100.0, "{} {fastest}", s.wind);
        s.apply(Settings::default());
        run(&mut s, 0.5);
        assert!(s.wind > 250.0);
        run(&mut s, 15.0);
        assert!(s.wind < 1.0);
    }

    #[test]
    fn wind_carries_small_balls_further() {
        let fall = |wind, r| {
            let mut s = windy(wind);
            let id = put(&mut s, r, 700.0, 300.0);
            while !s.ball(id).unwrap().grounded {
                s.step(DT, None);
            }
            s.ball(id).unwrap().x - 700.0
        };
        assert_eq!(fall(0.0, 12.0), 0.0);
        assert!(fall(100.0, 12.0) > 20.0 && fall(300.0, 12.0) > 2.0 * fall(100.0, 12.0));
        assert!(fall(300.0, 12.0) > 3.0 * fall(300.0, 50.0) && fall(300.0, 50.0) > 5.0);
        assert!(fall(-300.0, 12.0) < -50.0);
    }

    #[test]
    fn wind_rolls_small_balls_but_not_big_ones_or_snowmen() {
        let mut s = windy(300.0);
        let (small, big) = (put(&mut s, 12.0, 300.0, 900.0), put(&mut s, 40.0, 900.0, 900.0));
        run(&mut s, 1.0);
        let at = |s: &Sim, id| s.ball(id).unwrap().x;
        let (x, y) = (at(&s, small), at(&s, big));
        run(&mut s, 1.0);
        assert!(at(&s, small) > x + 30.0 && at(&s, big) == y);
        run(&mut s, 30.0);
        assert!(s.ball(big).is_some());
        let mut s = snowy();
        snowman(&mut s);
        (s.settings.wind, s.wind, s.next_wind) = (400.0, 400.0, 400.0);
        run(&mut s, 5.0);
        assert_eq!(s.snowmen().count(), 1);
    }

    /// Mean height of the left and the right third.
    fn sides(s: &Sim) -> (f32, f32) {
        let n = s.drift.len() / 3;
        let mean = |d: &[f32]| d.iter().sum::<f32>() / d.len() as f32;
        (mean(&s.drift[..n]), mean(&s.drift[2 * n..]))
    }

    fn blow_for_minutes(wind: f32) {
        let mut s = windy(wind);
        let calm = sides(&s);
        let mut high = false;
        for _ in 0..180 {
            run(&mut s, 1.0);
            s.grow(1.0);
            high |= s.spray.iter().any(|c| c.y < s.h - s.drift[s.col(c.x)] - 30.0);
        }
        let (left, right) = sides(&s);
        let (from, to) = if wind > 0.0 { (left / calm.0, right / calm.1) } else { (right / calm.1, left / calm.0) };
        assert!(high && from < 0.7 && to > 1.0, "{wind}: {from} {to}");
        assert!(s.drift.iter().all(|d| *d >= 0.0 && *d < s.max_drift() * 1.1));
    }

    #[test]
    fn wind_lifts_lying_snow_and_piles_it_up_on_the_right() {
        blow_for_minutes(300.0);
    }

    #[test]
    fn wind_lifts_lying_snow_and_piles_it_up_on_the_left() {
        blow_for_minutes(-300.0);
    }

    #[test]
    fn a_light_wind_lifts_nothing() {
        let mut s = windy(60.0);
        s.apply(Settings { wind: 60.0, ..Settings::default() });
        run(&mut s, 5.0);
        assert!(s.spray.is_empty() && !s.active());
    }

    /// A flat field of packed snow with nothing falling on it.
    fn field(wind: f32) -> Sim {
        let mut s = windy(wind);
        s.settings.snowfall = 0.0;
        // The middle of the screen is in balance at this height.
        let share = 60.0 / s.max_drift();
        s.cap.fill(share);
        s.drift.fill(60.0);
        s
    }

    #[test]
    fn fresh_snow_blows_away_sooner_than_packed_snow() {
        let blown = |loose, wind| {
            let mut s = field(wind);
            s.loose.fill(loose);
            s.step(DT * 4.0, None);
            s.spray.len()
        };
        assert_eq!(blown(0.0, 85.0), 0);
        assert!(blown(5.0, 85.0) > 0);
        assert!(blown(0.0, 300.0) > blown(0.0, 200.0));
    }

    #[test]
    fn blown_snow_is_neither_made_nor_lost() {
        let mut s = field(300.0);
        for (i, d) in s.drift.iter_mut().enumerate() {
            *d = if (100..200).contains(&i) { 40.0 } else { 0.0 };
        }
        let total = |s: &Sim| s.drift.iter().sum::<f32>() * COL + s.spray.iter().map(|g| g.area).sum::<f32>();
        let before = total(&s);
        run(&mut s, 1.5);
        assert!(s.spray.len() > 20 && (total(&s) / before - 1.0).abs() < 0.001);
    }

    #[test]
    fn a_hill_creeps_downwind() {
        let mut s = field(260.0);
        let hill = |i: usize| 60.0 * (-((i as f32 - 240.0) / 40.0).powi(2)).exp();
        s.drift.iter_mut().enumerate().for_each(|(i, d)| *d += hill(i));
        let before = s.drift.clone();
        run(&mut s, 40.0);
        let gain = |a: usize, b: usize| (a..b).map(|i| s.drift[i] - before[i]).sum::<f32>() / (b - a) as f32;
        assert!(gain(190, 235) < -2.0 && gain(250, 300) > 0.5, "{} {}", gain(190, 235), gain(250, 300));
    }

    #[test]
    fn dust_hangs_above_the_hopping_grains() {
        for wind in [300.0, -300.0] {
            let mut s = field(wind);
            let (mut dust, mut coarse) = (vec![], vec![]);
            for _ in 0..(10.0 / DT) as usize {
                s.step(DT, None);
                for g in s.spray.iter().filter(|g| g.r < DUST || g.r > 1.0) {
                    let to = if g.r < DUST { &mut dust } else { &mut coarse };
                    to.push(s.h - g.y - s.drift[s.col(g.x)]);
                }
            }
            let high = |v: &mut Vec<f32>| {
                v.sort_by(f32::total_cmp);
                v[v.len() * 9 / 10]
            };
            let (dust, coarse) = (high(&mut dust), high(&mut coarse));
            assert!(dust > HOPS && dust < 100.0 && coarse < dust * 0.7, "{wind}: {dust} {coarse}");
        }
    }

    #[test]
    fn blown_snow_piles_up_before_a_ball_and_buries_it() {
        for wind in [260.0, -260.0] {
            let mut s = field(wind);
            put(&mut s, 40.0, 720.0, 868.0);
            for _ in 0..(20.0 / DT) as usize {
                s.step(DT, None);
                let b = &s.balls[0];
                // Dust flies past in front of it.
                assert!(s.spray.iter().all(|g| g.r < DUST || (g.x - b.x).hypot(g.y - b.y) > b.r - 2.0));
            }
            let mean = |lo: i32, hi: i32| (lo..hi).map(|d| s.drift[s.col(720.0 + wind.signum() * d as f32)]).sum::<f32>() / (hi - lo) as f32;
            let (before, behind) = (mean(-150, -60), mean(60, 150));
            assert!(before > 68.0 && before > behind + 5.0, "{wind}: {before} {behind}");
            // It lay at 92 and does not ride up on the drift.
            assert!(s.h - s.balls[0].y < 100.0);
        }
    }

    #[test]
    fn rolling_grows_the_ball_and_leaves_a_trail() {
        let mut s = snowy();
        let before = s.drift[s.col(500.0)];
        roll(&mut s, 300.0, 700.0);
        assert!(s.balls[0].r > 15.0, "r = {}", s.balls[0].r);
        assert!(s.drift[s.col(500.0)] < before - 1.0);
        assert!(s.balls[0].grounded && !s.active());
    }

    #[test]
    fn snow_settles_on_a_ball_and_falls_off_in_the_hand() {
        let mut s = snowy();
        let id = put(&mut s, 40.0, 700.0, 300.0);
        run(&mut s, 3.0);
        s.grow(600.0);
        run(&mut s, 1.0);
        let b = s.ball(id).unwrap();
        let (x, y) = (b.x, b.y);
        assert_eq!((b.hat, b.r), (40.0 * HAT, 40.0));
        assert!(!s.active() && s.flakes.iter().all(|f| (f.x - x).hypot(f.y - y) > 39.0));
        s.press(x, y);
        s.step(DT, None);
        assert!(s.ball(id).unwrap().hat == 0.0 && s.chunks.len() > 50);
    }

    #[test]
    fn only_the_top_of_a_snowman_wears_a_hat_until_the_wind_takes_it() {
        let mut s = snowy();
        let ids = snowman(&mut s);
        s.grow(600.0);
        assert_eq!(ids.map(|id| s.ball(id).unwrap().hat > 0.0), [false, false, true]);
        // A click does not shake it off.
        let head = s.ball(ids[2]).unwrap();
        let (x, y) = (head.x, head.y);
        s.press(x, y);
        run(&mut s, 0.2);
        s.release();
        assert!(s.ball(ids[2]).unwrap().hat > 0.0);
        s.apply(Settings { wind: 300.0, ..Settings::default() });
        run(&mut s, 8.0);
        assert!(s.ball(ids[2]).unwrap().hat == 0.0);
    }

    #[test]
    fn a_plain_click_leaves_nothing() {
        let mut s = snowy();
        s.cap.fill(0.0);
        let before: f32 = s.drift.iter().sum();
        s.press(300.0, 958.0);
        s.step(DT, None);
        s.release();
        assert!(s.balls.is_empty());
        assert!((s.drift.iter().sum::<f32>() - before).abs() < 1.0);
        s.press(300.0, 100.0);
        assert!(s.held.is_none());
    }

    #[test]
    fn a_throw_shatters_and_returns_its_snow() {
        let mut s = snowy();
        s.drift.fill(20.0);
        s.cap.fill(0.0);
        put(&mut s, 20.0, 300.0, 500.0);
        s.press(300.0, 500.0);
        for i in 0..10 {
            s.drag(300.0 + 9.0 * i as f32, 500.0 - 6.0 * i as f32);
            s.step(DT, None);
        }
        s.release();
        assert!(s.balls[0].thrown);
        let before: f32 = s.drift.iter().sum();
        run(&mut s, 4.0);
        assert!(s.balls.is_empty() && s.chunks.is_empty());
        let gained = (s.drift.iter().sum::<f32>() - before) * COL;
        assert!((gained / (PI * 400.0) - 1.0).abs() < 0.05, "gained {gained}");
    }

    #[test]
    fn a_heap_is_a_low_rounded_mound() {
        let mut s = snowy();
        s.drift.fill(20.0);
        s.cap.fill(0.0);
        let id = put(&mut s, 40.0, 700.0, 800.0);
        s.balls[0].thrown = true;
        run(&mut s, 5.0);
        assert!(s.ball(id).is_none() && !s.active());
        let at = |x: f32| s.drift[s.col(x)] - 20.0;
        let (top, i) = (0..s.drift.len()).map(|i| (s.drift[i] - 20.0, i)).fold((0.0, 0), |a, b| if b.0 > a.0 { b } else { a });
        let x = i as f32 * COL;
        // A triangle loses a quarter of its height a quarter of the way down; a mound far less.
        let half = (0..200).find(|d| at(x + *d as f32 * COL) < top / 2.0).unwrap() as f32 * COL;
        let shoulder = (at(x - half / 2.0) + at(x + half / 2.0)) / 2.0;
        assert!(top < 45.0 && half > 35.0 && shoulder > top * 0.78);
    }

    #[test]
    fn a_throw_off_the_screen_is_gone() {
        let mut s = snowy();
        s.cap.fill(0.0);
        let before: f32 = s.drift.iter().sum();
        put(&mut s, 20.0, 1200.0, 400.0);
        s.press(1200.0, 400.0);
        for i in 0..20 {
            // The pointer reaches the edge and stays there before the button goes up.
            s.drag((1200.0 + 30.0 * i as f32).min(1439.0), 400.0);
            s.step(DT, None);
        }
        s.release();
        assert!(s.balls[0].thrown);
        run(&mut s, 2.0);
        assert!(s.balls.is_empty() && s.chunks.is_empty());
        assert!((s.drift.iter().sum::<f32>() - before).abs() < 1.0);
    }

    #[test]
    fn three_balls_make_a_snowman_and_a_snowball_beheads_it() {
        let mut s = snowy();
        let [base, body, head] = snowman(&mut s);
        assert_eq!(s.snowmen().count(), 1);
        assert_eq!(s.ball(head).unwrap().on.unwrap().0, body);

        // A fourth ball has no place on top.
        put(&mut s, 10.0, 700.0, 300.0);
        run(&mut s, 1.5);
        assert_eq!(s.balls.iter().map(|b| s.level(b)).max(), Some(2));

        let y = s.ball(head).unwrap().y;
        let id = put(&mut s, 10.0, 500.0, y);
        let ball = s.balls.iter_mut().find(|b| b.id == id).unwrap();
        (ball.vx, ball.vy, ball.thrown) = (1500.0, -120.0, true);
        run(&mut s, 3.0);
        assert_eq!(s.snowmen().count(), 0);
        assert!(s.ball(head).is_none() && s.ball(body).is_some() && s.ball(base).is_some());
    }

    #[test]
    fn a_bigger_ball_does_not_sit_on_a_smaller_one() {
        let mut s = snowy();
        let small = put(&mut s, 20.0, 700.0, 300.0);
        run(&mut s, 1.5);
        let big = put(&mut s, 40.0, 700.0, 300.0);
        run(&mut s, 1.5);
        let (a, b) = (s.ball(small).unwrap(), s.ball(big).unwrap());
        assert!(b.on.is_none() && (a.x - b.x).abs() > 50.0);
    }

    /// Grab the snowman's base and move the pointer by (dx, dy) over `secs`.
    fn pull(s: &mut Sim, dx: f32, dy: f32, secs: f32) {
        let (x, y) = (s.balls[0].x + 20.0, s.balls[0].y - 10.0);
        s.press(x, y);
        let n = (secs / DT) as usize;
        for i in 1..=n {
            let k = i as f32 / n as f32;
            s.drag(x + dx * k, y + dy * k);
            s.step(DT, None);
        }
    }

    #[test]
    fn a_snowman_pulled_gently_slides_whole() {
        let mut s = snowy();
        let [_, _, head] = snowman(&mut s);
        let (x, r, rot) = (s.balls[0].x, s.balls[0].r, s.balls[0].rot);
        pull(&mut s, 200.0, 0.0, 2.0);
        s.release();
        assert_eq!(s.snowmen().count(), 1);
        assert!((s.balls[0].x - x - 200.0).abs() < 5.0);
        assert!(s.balls[0].r == r && s.balls[0].rot == rot);
        assert!((s.ball(head).unwrap().x - s.balls[0].x).abs() < 20.0);
    }

    #[test]
    fn a_jerked_or_lifted_base_drops_what_stands_on_it() {
        for (dx, dy) in [(400.0, 0.0), (0.0, -300.0), (300.0, -300.0)] {
            let mut s = snowy();
            let [base, body, head] = snowman(&mut s);
            pull(&mut s, dx, dy, 0.2);
            assert!(s.balls.iter().all(|b| b.on.is_none()), "{dx} {dy}");
            s.release();
            assert_eq!(s.ball(base).unwrap().thrown, dy < 0.0);
            run(&mut s, DT * 2.0);
            // The throw does not break on the balls that are just falling off.
            assert!(s.ball(base).is_some());
            run(&mut s, 4.0);
            assert!([body, head].iter().all(|id| s.ball(*id).is_some_and(|b| b.grounded || b.on.is_some())));
        }
    }

    #[test]
    fn clicking_a_snowman_does_not_break_it() {
        let mut s = snowy();
        for id in snowman(&mut s) {
            let (x, y) = (s.ball(id).unwrap().x, s.ball(id).unwrap().y);
            s.press(x + 3.0, y);
            run(&mut s, 0.2);
            s.release();
            run(&mut s, 0.5);
            assert_eq!(s.snowmen().count(), 1);
        }
    }

    #[test]
    fn a_hit_body_does_not_carry_the_head_along() {
        let mut s = snowy();
        let [_, body, head] = snowman(&mut s);
        let y = s.ball(body).unwrap().y;
        put(&mut s, 12.0, 560.0, y);
        let ball = s.balls.last_mut().unwrap();
        (ball.vx, ball.vy, ball.thrown) = (1500.0, -60.0, true);
        run(&mut s, 0.2);
        assert!(s.ball(body).is_none_or(|b| b.on.is_none()) && s.ball(head).unwrap().on.is_none());
    }

    #[test]
    fn taking_the_base_away_drops_the_rest() {
        let mut s = snowy();
        let [base, ..] = snowman(&mut s);
        s.balls.retain(|b| b.id != base);
        run(&mut s, 2.0);
        assert_eq!(s.snowmen().count(), 0);
        assert!(s.balls.iter().all(|b| b.grounded || b.on.is_some()));
    }

    #[test]
    fn snow_is_easy_to_take() {
        let mut s = snowy();
        let surface = s.h - s.drift[s.col(300.0)];
        // From above the surface, straight up into the hand.
        s.press(300.0, surface - 20.0);
        assert!(s.balls[0].r > 10.0);
        s.drag(300.0, surface - 200.0);
        s.step(DT, None);
        assert!(!s.balls[0].grounded && s.balls[0].y == surface - 200.0);
        // Carried back and put down gently, it stays.
        s.drag(340.0, surface - 60.0);
        run(&mut s, 0.5);
        s.release();
        run(&mut s, 1.0);
        assert!(s.balls.len() == 1 && s.balls[0].grounded);
        // Thin snow gives a smaller ball, never more snow than there was.
        s.drift.fill(4.0);
        s.press(900.0, 940.0);
        assert!(s.balls[1].r > 5.0 && s.balls[1].r < 9.0);
    }

    #[test]
    fn a_flying_ball_sweeps_the_snowfall_along() {
        let mut s = snowy();
        put(&mut s, 20.0, 200.0, 400.0);
        (s.balls[0].vx, s.balls[0].vy, s.balls[0].thrown) = (1500.0, -300.0, true);
        run(&mut s, 0.4);
        let (near, far): (Vec<_>, Vec<_>) = s.flakes.iter().partition(|f| (f.y - 400.0).abs() < 100.0 && f.x > 200.0 && f.x < 800.0);
        let mean = |v: &[&Flake]| v.iter().map(|f| f.vx).sum::<f32>() / v.len() as f32;
        assert!(mean(&near) > 100.0 && mean(&far) < mean(&near) / 4.0, "{} {}", mean(&near), mean(&far));
    }

    #[test]
    fn a_flying_ball_stirs_blown_snow() {
        // Against the wind, just above the snow.
        let speed = |ball_wind| {
            let mut s = field(300.0);
            run(&mut s, 3.0);
            s.settings.ball_wind = ball_wind;
            put(&mut s, 20.0, 1000.0, 860.0);
            (s.balls[0].vx, s.balls[0].vy, s.balls[0].thrown) = (-1500.0, -100.0, true);
            run(&mut s, 0.2);
            let near = Vec::from_iter(s.spray.iter().filter(|g| g.x > 700.0 && g.x < 1000.0).map(|g| g.vx));
            near.iter().sum::<f32>() / near.len() as f32
        };
        let (stirred, still) = (speed(true), speed(false));
        assert!(stirred < still - 30.0, "{stirred} {still}");
    }

    #[test]
    fn the_mouse_makes_wind() {
        let (mut still, mut windy) = (snowy(), snowy());
        for i in 0..30 {
            still.step(DT, Some((0.0, 400.0)));
            windy.step(DT, Some((i as f32 * 40.0, 400.0)));
        }
        let speed = |s: &Sim| s.flakes.iter().map(|f| f.vx).sum::<f32>();
        assert!(speed(&windy) > speed(&still) + 500.0);
    }

    #[test]
    fn the_mouse_stirs_blown_snow() {
        let mut still = field(300.0);
        run(&mut still, 3.0);
        let mut windy = field(300.0);
        run(&mut windy, 3.0);
        // Against the wind, just above the snow.
        for i in 0..20 {
            still.step(DT, Some((720.0, 880.0)));
            windy.step(DT, Some((1100.0 - i as f32 * 40.0, 880.0)));
        }
        let speed = |s: &Sim| s.spray.iter().map(|g| g.vx).sum::<f32>() / s.spray.len() as f32;
        assert!(speed(&windy) < speed(&still) - 30.0, "{} {}", speed(&windy), speed(&still));
    }
}
