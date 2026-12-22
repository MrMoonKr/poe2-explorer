//! Particles and trails at a moment, worked out from time alone, so a paused or scrubbed animation shows the same effect each time.

use super::look::{Blend, Look};
use super::spec::{Count, Emitter, Face, Shape};
use super::{Anchor, Effects, ParticleMesh, When};
use crate::parsers::model::pose::{apply, turn, Mat4, Skeleton};
use std::collections::HashMap;
use std::sync::Arc;

/// Poses are taken this many times a second.
const TICKS: f64 = 60.0;
const MAX_BIRTHS: usize = 3000;
const MAX_SPRITES: usize = 30_000;
/// Model particles stop being added once the card would draw this many of their vertices in a frame.
pub const MAX_MODEL_VERTICES: usize = 3_000_000;
const STILL: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
/// Floats per vertex: position, texture coordinates, colour, then life, seed and atlas cell.
pub const VERTEX: usize = 13;
/// Floats per model particle: colour, life, seed and atlas cell, then its centre and the model's three axes.
pub const INSTANCE: usize = 20;
/// Floats per particle the graphics card moves itself: its start and age, its launch and emitter, its card, colour and the rest.
pub const PARTICLE: usize = 24;
/// Floats per emitter's motion as the graphics card plays it: acceleration and drag, wind and turbulence, then whether it bounces.
pub const PHYSICS: usize = 12;

/// Where the animation is: the clip, its length, and seconds since it started, counted across loops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    pub clip: Option<usize>,
    pub length: f32,
    pub looping: bool,
    pub now: f64,
}

impl Clock {
    fn lap(&self) -> i64 {
        if self.length > 0.0 && self.looping { (self.now / self.length as f64).floor() as i64 } else { 0 }
    }
}

/// Poses at the moments particles were born, kept while they live.
#[derive(Default)]
pub struct Poses {
    known: HashMap<(Option<usize>, i64), Arc<Vec<Mat4>>>,
}

impl Poses {
    pub(super) fn at(&mut self, skeleton: &Skeleton, clock: &Clock, t: f64) -> Arc<Vec<Mat4>> {
        // With no clip the bones keep the bind pose, the same at every moment: one copy does for all.
        let tick = if clock.clip.is_some() { (t * TICKS).round() as i64 } else { 0 };
        self.known
            .entry((clock.clip, tick))
            .or_insert_with(|| {
                let t = tick as f64 / TICKS;
                let in_clip = match clock.clip.and_then(|c| skeleton.clips.get(c)) {
                    Some(clip) if clock.length > 0.0 => {
                        let s = if clock.looping { t.rem_euclid(clock.length as f64) } else { t.clamp(0.0, clock.length as f64) };
                        s as f32 * clip.fps
                    }
                    _ => 0.0,
                };
                Arc::new(skeleton.pose(clock.clip, in_clip))
            })
            .clone()
    }

    fn forget(&mut self, clock: &Clock, keep: f64) {
        let now = (clock.now * TICKS) as i64;
        let (from, to) = (now - (keep * TICKS) as i64 - 2, now + 2);
        self.known.retain(|(clip, tick), _| *clip == clock.clip && (clip.is_none() || (from..=to).contains(tick)));
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Sprite {
    pub centre: [f32; 3],
    pub half: [f32; 2],
    pub roll: f32,
    pub motion: [f32; 3],
    pub colour: [f32; 4],
    /// The share of the alpha the look's life curve leaves.
    pub fade: f32,
    pub seed: f32,
    pub cell: f32,
    pub face: Face,
    /// The model drawn in place of the card, and how it is turned and sized before it faces the way the card would.
    pub mesh: Option<(usize, [[f32; 3]; 3])>,
    /// Where it was born, how it was sent, its age in seconds and its emitter, for the graphics card to fly it there again.
    pub start: [f32; 3],
    pub launch: [f32; 3],
    pub age: f32,
    pub emitter: u32,
    /// The share of its life gone.
    pub phase: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct RibbonPoint {
    /// The two edges; for a trail from one bone both are its centre and `half` gives the width.
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub half: f32,
    pub u: f32,
    pub colour: [f32; 4],
    pub fade: f32,
    /// The share of its life gone.
    pub phase: f32,
}

pub struct Batch {
    pub look: usize,
    pub blend: Blend,
    pub cells: [f32; 2],
    pub sprites: Vec<Sprite>,
    pub ribbons: Vec<Vec<RibbonPoint>>,
}

#[derive(Default)]
pub struct Frame {
    pub batches: Vec<Batch>,
    pub particles: usize,
    pub time: f32,
    /// Each emitter's motion, `PHYSICS` floats each, by emitter.
    pub physics: Vec<f32>,
}

/// One emitter's motion as the card plays it: what `flight` follows, plus the turbulence and the ground it bounces off.
pub(super) fn physics(e: &Emitter) -> [f32; PHYSICS] {
    [e.accel[0], e.accel[1], e.accel[2], e.drag, e.wind[0], e.wind[1], e.wind[2], e.turbulence, e.floor as u8 as f32, 0.0, 0.0, 0.0]
}

fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The same particle draws the same numbers every frame.
pub(super) struct Dice(u64);

impl Dice {
    pub(super) fn new(parts: &[u64]) -> Self {
        Self(parts.iter().fold(0x1234_5678, |h, p| mix64(h ^ p)))
    }

    fn roll(&mut self) -> f32 {
        self.0 = mix64(self.0);
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    fn between(&mut self, r: [f32; 2]) -> f32 {
        r[0] + (r[1] - r[0]) * self.roll()
    }

    fn signed(&mut self) -> f32 {
        self.roll() * 2.0 - 1.0
    }

    fn direction(&mut self) -> [f32; 3] {
        let z = self.signed();
        let a = self.roll() * std::f32::consts::TAU;
        let r = (1.0 - z * z).max(0.0).sqrt();
        [r * a.cos(), r * a.sin(), z]
    }

    /// A rotation drawn evenly from all of them, as the rows a point is carried by.
    fn turning(&mut self) -> [[f32; 3]; 3] {
        let (u, a, b) = (self.roll(), self.roll() * std::f32::consts::TAU, self.roll() * std::f32::consts::TAU);
        let (s, t) = ((1.0 - u).sqrt(), u.sqrt());
        let [x, y, z, w] = [s * a.sin(), s * a.cos(), t * b.sin(), t * b.cos()];
        [
            [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w)],
            [2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w)],
            [2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y)],
        ]
    }
}

pub(super) fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    a.map(|v| v * s)
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    let l = length(a);
    if l < 1e-6 { [0.0, 0.0, -1.0] } else { scale(a, 1.0 / l) }
}

/// The anchor's points in a pose, written into `out` to avoid per-particle heap allocations.
pub(super) fn points_into(anchor: &Anchor, pose: &[Mat4], out: &mut Vec<[f32; 3]>) {
    out.clear();
    out.extend(anchor.bones.iter().filter_map(|(bone, offset)| pose.get(*bone).map(|m| apply(m, *offset))));
}

/// The point `s` of the way along a run of points, by length.
fn along(points: &[[f32; 3]], s: f32) -> ([f32; 3], [f32; 3]) {
    if points.len() < 2 {
        return (points.first().copied().unwrap_or([0.0; 3]), [0.0, 0.0, -1.0]);
    }
    let total: f32 = points.windows(2).map(|w| length(sub(w[1], w[0]))).sum();
    let mut left = s.clamp(0.0, 1.0) * total;
    for i in 0..points.len() - 1 {
        let d = sub(points[i + 1], points[i]);
        let l = length(d);
        if left <= l || i == points.len() - 2 {
            let k = if l > 1e-6 { (left / l).min(1.0) } else { 0.0 };
            return (add(points[i], scale(d, k)), unit(d));
        }
        left -= l;
    }
    (points[0], [0.0, 0.0, -1.0])
}

/// A turn by the dice of up to an emitter's cone: the cosine of the angle and the way round, or `None` for no turn.
pub(super) type Stray = Option<[f32; 2]>;

/// No dice are rolled for a vector too short to turn, as none ever were.
fn stray(v: [f32; 3], cone: f32, dice: &mut Dice) -> Stray {
    (cone > 1e-4 && length(v) > 1e-6).then(|| [1.0 - dice.roll() * (1.0 - cone.min(std::f32::consts::PI).cos()), dice.roll() * std::f32::consts::TAU])
}

/// A vector turned by `stray`, keeping its length.
fn strayed(dir: [f32; 3], turn: Stray) -> [f32; 3] {
    let len = length(dir);
    let Some([cos, a]) = turn.filter(|_| len > 1e-6) else { return dir };
    let dir = scale(dir, 1.0 / len);
    let hint = if dir[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let u = unit(cross(dir, hint));
    let v = cross(dir, u);
    let sin = (1.0 - cos * cos).max(0.0).sqrt();
    scale(add(add(scale(dir, cos), scale(u, sin * a.cos())), scale(v, sin * a.sin())), len)
}

/// How a particle is placed and sent, as far as its dice say, before any pose: what `placed` turns into where it
/// starts and how it goes once the bones are known.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Recipe {
    /// How far along the bones it starts (a point or a line).
    pub along: f32,
    /// A line's way out from the bones, or a sphere's or ring's way out from the first bone.
    pub side: [f32; 3],
    pub radius: f32,
    /// The emitter's offset, in the first bone's frame.
    pub offset: [f32; 3],
    /// The turn of the way it is sent, and its speed that way.
    pub sent: Stray,
    pub speed: f32,
    /// A velocity in the first bone's frame, and its turn.
    pub local: Option<([f32; 3], Stray)>,
    /// A velocity in the world, already turned.
    pub world: [f32; 3],
}

/// The dice of a particle's place and launch, in the order they have always been rolled.
fn rolled(e: &Emitter, dice: &mut Dice, phase: f32) -> Recipe {
    let (along, side, radius) = match &e.shape {
        Shape::Point { lerp } => (dice.between(*lerp), [0.0; 3], 0.0),
        Shape::Line { from, to, radius } => {
            let ends = [dice.between(*from), dice.between(*to)];
            let s = dice.between(ends);
            let side = dice.direction();
            (s, side, radius * dice.roll().sqrt())
        }
        Shape::Sphere { radius, filled } => {
            let d = dice.direction();
            (0.0, d, if *filled > 0.5 { radius * dice.roll().cbrt() } else { *radius })
        }
        Shape::Circle { radius, filled } => {
            let a = dice.roll() * std::f32::consts::TAU;
            (0.0, [a.cos(), a.sin(), 0.0], if *filled > 0.5 { radius * dice.roll().sqrt() } else { *radius })
        }
    };
    let offset = e.offset.map(|r| dice.between(r));
    let sent = stray([0.0, 0.0, -1.0], e.cone, dice);
    let speed = e.along.varied(phase, dice.signed());
    let local = e.local.as_ref().map(|local| {
        let v: [f32; 3] = std::array::from_fn(|i| local[i].varied(phase, dice.signed()));
        (v, stray(v, e.cone, dice))
    });
    let mut world = e.world.as_ref().map_or([0.0; 3], |world| {
        let v = std::array::from_fn(|i| world[i].varied(phase, dice.signed()));
        strayed(v, stray(v, e.cone, dice))
    });
    // Rolled last, so the dice of emitters without it fall as they always have.
    if let Some(random) = &e.random {
        let speed = random.varied(phase, dice.signed());
        world = add(world, scale(dice.direction(), speed));
    }
    Recipe { along, side, radius, offset, sent, speed, local, world }
}

/// Where a particle starts and how it is sent, from its dice and the bones it is born on.
pub(super) fn placed(e: &Emitter, r: &Recipe, pose: &[Mat4], pts: &mut Vec<[f32; 3]>) -> ([f32; 3], [f32; 3]) {
    points_into(&e.anchor, pose, pts);
    let (mut at, dir) = match &e.shape {
        Shape::Point { .. } => (along(pts, r.along).0, [0.0, 0.0, -1.0]),
        Shape::Line { .. } => {
            let (p, d) = along(pts, r.along);
            let out = unit(cross(d, r.side));
            (add(p, scale(out, r.radius)), out)
        }
        Shape::Sphere { .. } | Shape::Circle { .. } => (add(pts.first().copied().unwrap_or_default(), scale(r.side, r.radius)), r.side),
    };
    let first = e.anchor.bones.first().and_then(|(b, _)| pose.get(*b));
    if r.offset != [0.0; 3] {
        at = add(at, first.map_or(r.offset, |m| turn(m, r.offset)));
    }
    let mut v0 = scale(strayed(dir, r.sent), r.speed);
    if let Some((v, sent)) = r.local {
        v0 = add(v0, strayed(first.map_or(v, |m| turn(m, v)), sent));
    }
    (at, add(v0, r.world))
}

/// The cycles that are running, as `(index, start)`, for births between `from` and `to`.
fn cycles(e: &Emitter, start: f64, end: Option<f64>, from: f64, to: f64) -> Vec<(i64, f64)> {
    let cycle = e.cycle as f64;
    let last = end.map_or(to, |end| end.min(to));
    if !e.continuous {
        return if start <= last && start + cycle >= from { vec![(0, start)] } else { Vec::new() };
    }
    let first_raw = ((from - start) / cycle).floor().max(if end.is_some() { 0.0 } else { f64::MIN }) as i64;
    let last_k = ((last - start) / cycle).floor() as i64;
    // Cap keeps the newest 400 cycles rather than dropping current particles.
    let first = first_raw.max(last_k.saturating_sub(399));
    let mut out = Vec::new();
    let mut k = first;
    while k <= last_k && start + k as f64 * cycle <= last && out.len() < 400 {
        out.push((k, start + k as f64 * cycle));
        k += 1;
    }
    out
}

/// Birth times in one cycle, each with its number in the cycle.
fn births(e: &Emitter, id: u64, k: i64, begin: f64, from: f64, to: f64, out: &mut Vec<(f64, u64, f32)>) {
    let cycle = e.cycle as f64;
    match &e.count {
        Count::Rate(rate) => {
            const STEPS: usize = 16;
            let cycle_total: f64 = (0..STEPS)
                .map(|step| rate.at(((step as f64 + 0.5) / STEPS as f64) as f32).max(0.0) as f64 * cycle / STEPS as f64)
                .sum();
            // Carry fractional births across cycles so low-rate short-cycle emitters still spawn.
            let mut owed = if e.continuous && cycle_total > 0.0 {
                (k as f64 * cycle_total).rem_euclid(1.0)
            } else {
                0.0
            };
            let mut n = 0u64;
            for step in 0..STEPS {
                let (a, b) = (step as f64 / STEPS as f64, (step + 1) as f64 / STEPS as f64);
                let per_second = rate.at(((a + b) * 0.5) as f32).max(0.0) as f64;
                let due = per_second * cycle / STEPS as f64;
                let whole = (owed + due).floor();
                for i in 0..whole as u64 {
                    let t = begin + (a + (b - a) * ((i as f64 + 1.0 - owed) / due.max(1e-9)).min(1.0)) * cycle;
                    if t >= from && t <= to && out.len() < MAX_BIRTHS {
                        out.push((t, mix64(id ^ ((k as u64) << 20) ^ n), ((t - begin) / cycle) as f32));
                    }
                    n += 1;
                }
                owed += due - whole;
            }
        }
        Count::PerCycle { min, max, burst } => {
            let mut dice = Dice::new(&[id, k as u64, 7]);
            let total = dice.between([*min, *max]).round().max(0.0) as u64;
            let at_once = ((total as f32) * burst.clamp(0.0, 1.0)).round() as u64;
            for n in 0..total {
                let t = if n < at_once { begin } else { begin + cycle * ((n - at_once) as f64 + 0.5) / (total - at_once) as f64 };
                if t >= from && t <= to && out.len() < MAX_BIRTHS {
                    out.push((t, mix64(id ^ ((k as u64) << 20) ^ n), ((t - begin) / cycle) as f32));
                }
            }
        }
    }
}

/// The windows, in time since the clip first started, an effect runs in.
fn windows(when: &When, own: f32, once: bool, clock: &Clock, clip_name: Option<&str>) -> Vec<(f64, Option<f64>)> {
    let length = clock.length as f64;
    let lap = clock.lap();
    let laps = if clock.looping && length > 0.0 { lap - 1..=lap } else { 0..=0 };
    match when {
        When::Always if once => laps.map(|l| (l as f64 * length, None)).collect(),
        When::Always => vec![(0.0, None)],
        When::During { clip, start, end } => {
            if clip_name.is_none_or(|name| !name.eq_ignore_ascii_case(clip)) {
                return Vec::new();
            }
            laps.map(|l| {
                let base = l as f64 * length;
                let stop = end.unwrap_or(start + own).max(*start);
                (base + *start as f64, Some(base + stop as f64))
            })
            .collect()
        }
    }
}

/// Speed out from the start: `v0` slowed by drag toward the wind and pushed by the acceleration, after `t` seconds.
fn flight(e: &Emitter, v0: [f32; 3], t: f32) -> ([f32; 3], [f32; 3]) {
    if e.drag > 1e-4 {
        let k = e.drag;
        let terminal = add(scale(e.accel, 1.0 / k), e.wind);
        let decay = (-k * t).exp();
        let moved = add(scale(terminal, t), scale(sub(v0, terminal), (1.0 - decay) / k));
        (moved, add(terminal, scale(sub(v0, terminal), decay)))
    } else {
        let v0 = add(v0, e.wind);
        (add(scale(v0, t), scale(e.accel, 0.5 * t * t)), add(v0, scale(e.accel, t)))
    }
}

fn life_scale(look: &Look, f: f32, luck: f32) -> [f32; 3] {
    let mut s = look.size_life.iter().map(|c| c.at(f)).product::<f32>();
    s *= look.size_range[0] + (look.size_range[1] - look.size_range[0]) * luck;
    match &look.size_xyz {
        Some(xyz) => [s * xyz[0].at(f), s * xyz[1].at(f), s * xyz[2].at(f)],
        None => [s, s, s],
    }
}

pub(super) fn shade(look: &Look, f: f32) -> ([f32; 4], f32) {
    let mut c = look.colour_life.as_ref().map_or([1.0; 4], |c| c.at(f));
    c = [c[0] * look.tint[0], c[1] * look.tint[1], c[2] * look.tint[2], c[3]];
    if let Some(b) = &look.brightness_life {
        let k = b.at(f);
        c = [c[0] * k, c[1] * k, c[2] * k, c[3]];
    }
    (c, look.alpha_life.as_ref().map_or(1.0, |a| a.at(f).clamp(0.0, 4.0)))
}

pub(super) fn times(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|i| a[i] * b[i])
}

/// What a particle takes at birth and keeps all its life: where it starts and how it is sent, and every number its dice give.
pub(super) struct Born {
    pub at: [f32; 3],
    pub v0: [f32; 3],
    /// What `at` and `v0` came from, to place it again on other bones.
    pub recipe: Recipe,
    /// Its size from the emitter's size over the cycle.
    pub size: f32,
    /// Where in the life size's variance it falls, in `[-1, 1]`; 0 with no life size.
    pub size_luck_signed: f32,
    pub tint: [f32; 4],
    pub roll: f32,
    pub spin: f32,
    pub seed: f32,
    /// Where in each look's size range it falls, and in its roll range.
    pub size_luck: f32,
    pub look_roll: f32,
    /// The phase of the processor's wobble, for an emitter with turbulence.
    pub wobble: f32,
    pub turned: Option<[[f32; 3]; 3]>,
}

/// The rest of a particle's dice after its life, in the order they have always been rolled, so every path draws the same particle.
pub(super) fn born(e: &Emitter, dice: &mut Dice, phase: f32, pose: &[Mat4], pts: &mut Vec<[f32; 3]>) -> Born {
    let recipe = rolled(e, dice, phase);
    let (at, v0) = placed(e, &recipe, pose, pts);
    let wobble = if e.turbulence > 0.0 { dice.roll() * 100.0 } else { 0.0 };
    let size = e.size.varied(phase, dice.signed()).max(0.0);
    let size_luck_signed = if e.life_size.is_some() { dice.signed() } else { 0.0 };
    let tint = e.tint.as_ref().map_or([1.0; 4], |c| c.at(phase));
    let roll = dice.between(e.roll);
    let spin = dice.between(e.spin);
    let seed = dice.roll();
    let size_luck = dice.roll();
    let look_roll = dice.roll();
    let turned = e.mesh.map(|_| if e.tumble { dice.turning() } else { STILL });
    Born { at, v0, recipe, size, size_luck_signed, tint, roll, spin, seed, size_luck, look_roll, wobble, turned }
}

/// Births between `from` and `to` (both included) of emitter `ei`, as `(time, id, phase in the cycle)`.
pub(super) fn births_between(e: &Emitter, ei: usize, clock: &Clock, clip_name: Option<&str>, from: f64, to: f64) -> Vec<(f64, u64, f32)> {
    let mut born = Vec::new();
    for (start, end) in windows(&e.when, e.cycle, !e.continuous, clock, clip_name) {
        for (k, begin) in cycles(e, start, end, from, to).into_iter().rev() {
            births(e, ei as u64, k, begin, from.max(start), to.min(end.unwrap_or(f64::MAX)), &mut born);
        }
    }
    born
}

/// A particle's life in seconds, the first number its dice give.
pub(super) fn life_of(e: &Emitter, dice: &mut Dice) -> f32 {
    dice.between(e.life).max(0.02)
}

struct Builder<'a> {
    effects: &'a Effects,
    batches: Vec<Batch>,
    index: HashMap<(usize, u8, u32, u32), usize>,
}

impl Builder<'_> {
    fn batch(&mut self, look: usize, blend: Option<Blend>, cells: [f32; 2]) -> &mut Batch {
        let blend = blend.unwrap_or(self.effects.looks[look].blend);
        let key = (look, blend as u8, cells[0].to_bits(), cells[1].to_bits());
        let at = *self.index.entry(key).or_insert_with(|| {
            self.batches.push(Batch { look, blend, cells, sprites: Vec::new(), ribbons: Vec::new() });
            self.batches.len() - 1
        });
        &mut self.batches[at]
    }
}

/// Every particle and trail alive at `clock.now`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn frame(effects: &Effects, skeleton: &Skeleton, clock: &Clock, poses: &mut Poses) -> Frame {
    frame_without(effects, skeleton, clock, poses, &[])
}

/// `frame`, less the emitters `left` marks, which something else keeps.
pub fn frame_without(effects: &Effects, skeleton: &Skeleton, clock: &Clock, poses: &mut Poses, left: &[bool]) -> Frame {
    let clip_name = clock.clip.and_then(|c| skeleton.clips.get(c)).map(|c| c.name.as_str());
    let now = clock.now;
    let mut b = Builder { effects, batches: Vec::new(), index: HashMap::new() };
    let mut particles = 0;
    let mut keep = 0.5_f64;
    let present = poses.at(skeleton, clock, now);
    let mut pts_buf: Vec<[f32; 3]> = Vec::new();
    for (ei, e) in effects.emitters.iter().enumerate() {
        let longest = e.life[1].max(e.life[0]) as f64;
        keep = keep.max(longest);
        if left.get(ei).copied().unwrap_or(false) {
            continue;
        }
        for (t, id, phase) in births_between(e, ei, clock, clip_name, now - longest, now) {
            let mut dice = Dice::new(&[id]);
            let life = life_of(e, &mut dice);
            let age = (now - t) as f32;
            if !(0.0..life).contains(&age) {
                continue;
            }
            let f = age / life;
            let pose = if e.locked { present.clone() } else { poses.at(skeleton, clock, t) };
            let Born { at, v0, recipe: _, size, size_luck_signed, tint, roll, spin, seed, size_luck, look_roll, wobble, turned } = born(e, &mut dice, phase, &pose, &mut pts_buf);
            let (moved, velocity) = flight(e, v0, age);
            let mut centre = add(at, moved);
            if e.turbulence > 0.0 {
                let reach = e.turbulence * 0.08 * age.min(1.0);
                let s = wobble;
                centre = add(centre, [(age * 2.1 + s).sin() * reach, (age * 1.7 + s * 1.3).sin() * reach, (age * 2.5 + s * 0.7).sin() * reach]);
            }
            if e.floor {
                centre[2] = centre[2].min(0.0);
            }
            let size = size * e.life_size.as_ref().map_or(1.0, |c| c.varied(f, size_luck_signed).max(0.0));
            let colour = times(tint, e.life_colour.as_ref().map_or([1.0; 4], |c| c.at(f)));
            let stretch = e.stretch.as_ref().map_or(1.0, |c| c.at(f).max(0.05));
            let roll = roll + spin * age;
            let cell = if e.frame_rate > 0.0 { (f * e.frames[0] * e.frames[1] * e.frame_rate).floor() } else { -1.0 };
            let mesh = e.mesh.zip(turned);
            for &look_at in e.looks.iter().filter(|&&at| effects.looks[at].left_out.is_none()) {
                let look = &effects.looks[look_at];
                let scale_xyz = life_scale(look, f, size_luck);
                let (life_colour, fade) = shade(look, f);
                let speed = length(velocity);
                let stretch = if e.face == Face::Motion && e.stretch.is_none() { 1.0 + (speed / 400.0).min(2.0) } else { stretch };
                // A model is drawn at its own size times the particle's, whatever size a card would be.
                let k = [size * scale_xyz[0], size * scale_xyz[1] * stretch, size * scale_xyz[2]];
                let sprite = Sprite {
                    centre: add(centre, look.lift),
                    half: [e.card * k[0], e.card * k[1]],
                    roll: roll + look.roll[0] + (look.roll[1] - look.roll[0]) * look_roll,
                    motion: velocity,
                    colour: times(colour, life_colour),
                    fade,
                    seed,
                    cell: look.flipbook.map_or(cell, |fl| super::look::flipbook_cell(look.flipbook_play, fl[0] * fl[1], f, now as f32, seed)),
                    face: e.face,
                    mesh: mesh.map(|(m, turned)| (m, turned.map(|row| std::array::from_fn(|j| row[j] * k[j])))),
                    start: add(at, look.lift),
                    launch: v0,
                    age,
                    emitter: ei as u32,
                    phase: f,
                };
                if sprite.half[0] > 1e-3 && sprite.colour[3] * sprite.fade > 1e-3 && particles < MAX_SPRITES {
                    particles += 1;
                    b.batch(look_at, e.blend, e.frames).sprites.push(sprite);
                }
            }
        }
    }
    for t in &effects.trails {
        let Some(look_at) = t.look.filter(|&at| effects.looks[at].left_out.is_none()) else { continue };
        keep = keep.max(t.duration as f64);
        for (start, end) in windows(&t.when, 0.5, false, clock, clip_name) {
            let (from, to) = ((now - t.duration as f64).max(start), now.min(end.unwrap_or(f64::MAX)));
            if to <= from {
                continue;
            }
            let look = &effects.looks[look_at];
            let mut ribbon = Vec::new();
            let (first, last) = ((from * TICKS).ceil() as i64, (to * TICKS).floor() as i64);
            let ticks = std::iter::once(to).chain((first..=last).rev().map(|k| k as f64 / TICKS)).chain(std::iter::once(from));
            let mut prev_s: Option<f64> = None;
            let mut prev_mid: Option<[f32; 3]> = None;
            let mut distance = 0.0_f32;
            for s in ticks {
                if prev_s.is_some_and(|p| (p - s).abs() < 1e-5) {
                    continue;
                }
                prev_s = Some(s);
                let pose = if (s - now).abs() < 1e-6 { present.clone() } else { poses.at(skeleton, clock, s) };
                points_into(&t.anchor, &pose, &mut pts_buf);
                let (Some(a), Some(z)) = (pts_buf.first().copied(), pts_buf.last().copied()) else { continue };
                let f = ((now - s) as f32 / t.duration).clamp(0.0, 1.0);
                let spread = t.scale.at(f);
                let size = if look.size_life.is_empty() { t.width } else { look.size_life.iter().map(|c| c.at(f)).product::<f32>() };
                let middle = scale(add(a, z), 0.5);
                if let Some(prev) = prev_mid {
                    distance += length(sub(middle, prev));
                }
                prev_mid = Some(middle);
                let u = if look.standing { distance * 0.01 * t.texture_stretch } else { f * t.texture_stretch };
                let (life_colour, fade) = shade(look, f);
                ribbon.push(RibbonPoint {
                    a: add(middle, scale(sub(a, middle), spread)),
                    b: add(middle, scale(sub(z, middle), spread)),
                    half: 0.5 * spread * size,
                    u,
                    colour: times(t.colour.at(f), life_colour),
                    fade,
                    phase: f,
                });
            }
            if ribbon.len() >= 2 {
                b.batch(look_at, None, [1.0, 1.0]).ribbons.push(ribbon);
            }
        }
    }
    poses.forget(clock, keep);
    let physics = effects.emitters.iter().flat_map(physics).collect();
    Frame { batches: b.batches, particles, time: now as f32, physics }
}

/// One batch's run of vertices, or of instances of one particle model.
#[derive(Debug, Clone, Copy)]
pub struct Run {
    pub batch: usize,
    pub first: usize,
    pub count: usize,
    pub model: Option<usize>,
}

/// What a frame's particles are drawn from: cards and ribbons as `VERTEX` floats a vertex, model particles as `INSTANCE` floats each.
#[derive(Default)]
pub struct Pieces {
    pub vertices: Vec<f32>,
    pub instances: Vec<f32>,
    pub runs: Vec<Run>,
}

#[allow(clippy::too_many_arguments)]
fn vertex(out: &mut Vec<f32>, p: [f32; 3], uv: [f32; 2], colour: [f32; 4], fade: f32, seed: f32, cell: f32, phase: f32) {
    out.extend_from_slice(&p);
    out.extend_from_slice(&uv);
    out.extend_from_slice(&colour);
    out.extend_from_slice(&[fade, seed, cell, phase]);
}

/// The cards the graphics card flies and turns itself, `PARTICLE` floats each, a run a batch, unsorted.
/// The last float of each is its run's number, by which the card sorts them.
#[derive(Default)]
pub struct Particles {
    pub data: Vec<f32>,
    pub runs: Vec<Run>,
}

pub fn particles(frame: &Frame) -> Particles {
    let mut out = Particles::default();
    for (bi, batch) in frame.batches.iter().enumerate() {
        let first = out.data.len() / PARTICLE;
        let group = out.runs.len() as f32;
        for s in batch.sprites.iter().filter(|s| s.mesh.is_none()) {
            let face = match s.face {
                Face::Camera => 0.0,
                Face::Motion => 1.0,
                Face::Ground => 2.0,
            };
            out.data.extend_from_slice(&[s.start[0], s.start[1], s.start[2], s.age]);
            out.data.extend_from_slice(&[s.launch[0], s.launch[1], s.launch[2], s.emitter as f32]);
            out.data.extend_from_slice(&[s.half[0], s.half[1], s.roll, face]);
            out.data.extend_from_slice(&s.colour);
            out.data.extend_from_slice(&[s.fade, s.seed, s.cell, group]);
            out.data.extend_from_slice(&[s.phase, 0.0, 0.0, 0.0]);
        }
        let count = out.data.len() / PARTICLE - first;
        if count > 0 {
            out.runs.push(Run { batch: bi, first, count, model: None });
        }
    }
    out
}

/// The frame as triangles facing a camera that looks along `fwd` from `eye`, its screen axes `right` and `up`.
/// `cards` false leaves the plain cards out, for the graphics card to make from `particles`.
#[allow(clippy::too_many_arguments)]
pub fn triangles(frame: &Frame, meshes: &[ParticleMesh], right: [f32; 3], up: [f32; 3], fwd: [f32; 3], eye: [f32; 3], cards: bool) -> Pieces {
    let Pieces { vertices: mut out, mut instances, mut runs } = Pieces::default();
    let mut model_vertices = 0;
    for (bi, batch) in frame.batches.iter().enumerate() {
        let first = out.len() / VERTEX;
        let mut order: Vec<usize> = (0..batch.sprites.len()).collect();
        if batch.blend != Blend::Additive {
            let depth = |s: &Sprite| dot(sub(s.centre, eye), fwd);
            order.sort_by(|a, b| depth(&batch.sprites[*b]).total_cmp(&depth(&batch.sprites[*a])));
        }
        let mut models: Vec<(usize, Vec<f32>)> = Vec::new();
        for s in order.iter().map(|i| &batch.sprites[*i]) {
            let (c, sn) = (s.roll.cos(), s.roll.sin());
            let (x, y) = match s.face {
                Face::Camera => (add(scale(right, c), scale(up, sn)), add(scale(right, -sn), scale(up, c))),
                Face::Ground => ([c, sn, 0.0], [-sn, c, 0.0]),
                Face::Motion => {
                    let flat = sub(s.motion, scale(fwd, dot(s.motion, fwd)));
                    if length(flat) < 1e-3 {
                        (right, up)
                    } else {
                        let axis = unit(flat);
                        (unit(cross(fwd, axis)), axis)
                    }
                }
            };
            if let Some((m, turned)) = s.mesh {
                let Some(mesh) = meshes.get(m).filter(|mesh| model_vertices + mesh.corners.len() <= MAX_MODEL_VERTICES) else { continue };
                model_vertices += mesh.corners.len();
                let basis = [x, y, cross(x, y)];
                let axis = |i: usize| (0..3).fold([0.0; 3], |sum, j| add(sum, scale(basis[j], turned[i][j])));
                let at = match models.iter().position(|(n, _)| *n == m) {
                    Some(at) => at,
                    None => {
                        models.push((m, Vec::new()));
                        models.len() - 1
                    }
                };
                let list = &mut models[at].1;
                list.extend_from_slice(&s.colour);
                list.extend_from_slice(&[s.fade, s.seed, s.cell]);
                list.extend_from_slice(&s.centre);
                (0..3).for_each(|i| list.extend_from_slice(&axis(i)));
                list.push(s.phase);
                continue;
            }
            if !cards {
                continue;
            }
            let corner = |sx: f32, sy: f32| add(s.centre, add(scale(x, sx * s.half[0]), scale(y, sy * s.half[1])));
            let quad = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
            for (sx, sy) in quad {
                vertex(&mut out, corner(sx, sy), [0.5 + 0.5 * sx, 0.5 - 0.5 * sy], s.colour, s.fade, s.seed, s.cell, s.phase);
            }
        }
        for ribbon in &batch.ribbons {
            let edges: Vec<([f32; 3], [f32; 3])> = (0..ribbon.len())
                .map(|i| {
                    let p = &ribbon[i];
                    if p.half <= 0.0 || length(sub(p.a, p.b)) > 1e-3 {
                        return (p.a, p.b);
                    }
                    let tangent = sub(ribbon[(i + 1).min(ribbon.len() - 1)].a, ribbon[i.saturating_sub(1)].a);
                    let side = unit(cross(tangent, sub(eye, p.a)));
                    (sub(p.a, scale(side, p.half)), add(p.a, scale(side, p.half)))
                })
                .collect();
            for i in 0..ribbon.len() - 1 {
                let (p, q) = (&ribbon[i], &ribbon[i + 1]);
                let ((pa, pb), (qa, qb)) = (edges[i], edges[i + 1]);
                for (at, uv, point) in [(pa, [p.u, 0.0], p), (pb, [p.u, 1.0], p), (qb, [q.u, 1.0], q), (pa, [p.u, 0.0], p), (qb, [q.u, 1.0], q), (qa, [q.u, 0.0], q)] {
                    vertex(&mut out, at, uv, point.colour, point.fade, 0.5, -1.0, point.phase);
                }
            }
        }
        let count = out.len() / VERTEX - first;
        if count > 0 {
            runs.push(Run { batch: bi, first, count, model: None });
        }
        for (m, list) in models {
            runs.push(Run { batch: bi, first: instances.len() / INSTANCE, count: list.len() / INSTANCE, model: Some(m) });
            instances.extend(list);
        }
    }
    Pieces { vertices: out, instances, runs }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parsers::effects::curve::Curve;

    fn emitter(count: Count, continuous: bool) -> Emitter {
        Emitter { count, continuous, cycle: 1.0, life: [0.5, 0.5], ..Emitter::default() }
    }

    #[test]
    fn a_model_particle_is_drawn_as_its_triangles_at_the_particle_size() {
        let doubled = STILL.map(|row| row.map(|v| v * 2.0));
        let sprite = Sprite { centre: [10.0, 0.0, -50.0], half: [20.0; 2], roll: 0.0, motion: [0.0; 3], colour: [1.0; 4], fade: 1.0, seed: 0.5, cell: -1.0, face: Face::Ground, mesh: Some((0, doubled)), start: [0.0; 3], launch: [0.0; 3], age: 0.0, emitter: 0, phase: 0.0 };
        let frame = Frame { batches: vec![Batch { look: 0, blend: Blend::Additive, cells: [1.0, 1.0], sprites: vec![sprite], ribbons: Vec::new() }], particles: 1, time: 0.0, physics: Vec::new() };
        let meshes = [ParticleMesh { corners: vec![([1.0, 0.0, 0.0], [1.0, 0.0]), ([0.0, 1.0, 0.0], [0.0, 1.0]), ([0.0, 0.0, -3.0], [0.0, 0.0])], normals: vec![[0.0, 0.0, 1.0]; 3] }];
        let pieces = triangles(&frame, &meshes, [1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0.0, -500.0, -50.0], true);
        assert!(pieces.vertices.is_empty());
        assert_eq!((pieces.instances.len(), pieces.runs[0].count, pieces.runs[0].model), (INSTANCE, 1, Some(0)));
        let i = &pieces.instances;
        let place = |p: [f32; 3]| -> [f32; 3] { std::array::from_fn(|k| i[7 + k] + p[0] * i[10 + k] + p[1] * i[13 + k] + p[2] * i[16 + k]) };
        let corners: Vec<[f32; 3]> = meshes[0].corners.iter().map(|(p, _)| place(*p)).collect();
        assert_eq!(corners, vec![[12.0, 0.0, -50.0], [10.0, 2.0, -50.0], [10.0, 0.0, -56.0]]);
        assert_eq!(&i[..7], &[1.0, 1.0, 1.0, 1.0, 1.0, 0.5, -1.0]);
    }

    #[test]
    fn a_random_launch_goes_every_way_at_its_speed() {
        let e = Emitter { random: Some(crate::parsers::effects::curve::Curve::constant(855.0)), ..emitter(Count::Rate(Default::default()), false) };
        let mut sum = [0.0f32; 3];
        for seed in 0..200u64 {
            let r = rolled(&e, &mut Dice::new(&[seed]), 0.0);
            assert!((length(r.world) - 855.0).abs() < 0.5, "{:?}", r.world);
            sum = add(sum, scale(r.world, 1.0 / 855.0));
        }
        // Spread over the sphere, the directions nearly cancel out.
        assert!(length(sum) < 40.0, "{sum:?}");
    }

    #[test]
    fn a_random_turn_keeps_lengths_and_handedness() {
        let mut dice = Dice::new(&[42]);
        for _ in 0..20 {
            let r = dice.turning();
            for row in r {
                assert!((dot(row, row) - 1.0).abs() < 1e-4);
            }
            assert!((dot(cross(r[0], r[1]), r[2]) - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn a_steady_rate_gives_that_many_births_a_second() {
        let e = emitter(Count::Rate(Curve::constant(20.0)), true);
        let mut out = Vec::new();
        for (k, begin) in cycles(&e, 0.0, None, 3.0, 5.0) {
            births(&e, 1, k, begin, 3.0, 5.0, &mut out);
        }
        assert!((39..=41).contains(&out.len()), "{} births", out.len());
        assert!(out.iter().all(|(t, _, _)| (3.0..=5.0).contains(t)));
    }

    #[test]
    fn a_burst_comes_at_the_start_of_each_cycle() {
        let e = emitter(Count::PerCycle { min: 4.0, max: 4.0, burst: 1.0 }, true);
        let mut out = Vec::new();
        for (k, begin) in cycles(&e, 0.0, Some(2.5), 0.0, 10.0) {
            births(&e, 1, k, begin, 0.0, 10.0, &mut out);
        }
        let mut times: Vec<f64> = out.iter().map(|(t, _, _)| *t).collect();
        times.dedup();
        assert_eq!(times, vec![0.0, 1.0, 2.0]);
        assert_eq!(out.len(), 12);
    }

    #[test]
    fn drag_brings_a_particle_to_the_wind_and_gravity_pulls_down() {
        let mut e = emitter(Count::Rate(Curve::constant(1.0)), true);
        e.drag = 4.0;
        e.wind = [100.0, 0.0, 0.0];
        let (_, v) = flight(&e, [0.0, 0.0, -500.0], 5.0);
        assert!((v[0] - 100.0).abs() < 1.0 && v[2].abs() < 1.0);
        e.drag = 0.0;
        e.wind = [0.0; 3];
        e.accel = [0.0, 0.0, 981.0];
        let (moved, _) = flight(&e, [0.0; 3], 1.0);
        assert!((moved[2] - 490.5).abs() < 0.1);
    }

    #[test]
    fn an_event_runs_in_this_lap_and_the_last() {
        let clock = Clock { clip: Some(0), length: 2.0, looping: true, now: 5.0 };
        let when = When::During { clip: "attack".to_string(), start: 0.5, end: Some(1.0) };
        assert_eq!(windows(&when, 1.0, false, &clock, Some("Attack")), vec![(2.5, Some(3.0)), (4.5, Some(5.0))]);
        assert!(windows(&when, 1.0, false, &clock, Some("idle")).is_empty());
    }
}
