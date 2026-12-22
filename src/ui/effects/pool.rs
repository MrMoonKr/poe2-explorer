//! Particles the graphics card keeps from frame to frame, as the game's GPU particles do.
//!
//! The processor works out each particle once, when it is born: where it starts, how it is sent and what its dice give,
//! written into a slot of the pool as `RECORD` floats. The card keeps where each particle is and how fast it goes, flies
//! it on by however long passed since it last did, and works out its size, colour and fade from its age through tables of
//! its emitter's and look's life curves, `SAMPLES` samples each. When a particle's life ends the processor empties its slot.
//!
//! A clock that goes back, jumps ahead or changes clip starts the pool again from the particles alive at that moment,
//! each worked out from its birth as `sim::frame` would, and the card flies each from its birth to now once.
//! A particle that moves with its bones is placed again every frame: the processor keeps only what its dice gave
//! (`sim::Recipe`), sends where the bones are now (`Frame::holds`), and the card places it on them and flies it from its
//! birth. A model particle is laid out as an instance of its model once the slots are sorted. The trails stay with
//! `sim::frame`.

use super::look::{Blend, Look};
use super::sim::{self, Clock, Dice, Poses};
use super::spec::{Emitter, Face, Shape};
use super::Effects;
use crate::parsers::model::pose::{Mat4, Skeleton};
use std::collections::HashMap;
use std::sync::Arc;

/// Floats a slot takes, fifteen groups of four: where it starts and when it was born, how it was sent and its emitter,
/// its life, size, roll and spin, its tint, its table, size variance, seed and facing, its atlas cells, card size and run,
/// its generation, stretch and bones; the three rows its model is turned by (the first's fourth its custom flags); then, for one that moves with its bones,
/// what its dice gave (`sim::Recipe`).
pub const RECORD: usize = 60;
/// Floats each emitter takes at the start of `Frame::holds`: the rows its first bone turns by, then where its points
/// start among the points that follow, how many there are and how it is placed on them.
pub const HOLD: usize = 16;
/// Samples of each table, from birth to death.
pub const SAMPLES: usize = 64;
/// Floats a sample takes: life size, width, height and stretch; colour; fade.
pub const ROW: usize = 12;
/// At most this many particles are kept.
const MAX_SLOTS: usize = 60_000;
/// A clock that moves on by more than this starts the pool again rather than flying everything that far.
const LONGEST_STEP: f64 = 0.25;

/// One run of particles drawn with one look: where the card's drawing order puts them.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub look: usize,
    pub blend: Blend,
    pub cells: [f32; 2],
    /// The particle model each is drawn as, or `None` for cards.
    pub model: Option<usize>,
    /// About the most a card of the run reaches either side of its middle, in centimetres.
    pub reach: f32,
    pub first: usize,
    pub count: usize,
}

/// What the card needs this frame: the slots, which changed since the last frame, the tables and the runs.
#[derive(Clone)]
pub struct Frame {
    /// Tells one pool from another, so the card knows when what it keeps is someone else's.
    pub id: u64,
    pub version: u64,
    /// Every slot changed: the card writes them all, not only `dirty`.
    pub full: bool,
    pub records: Arc<Vec<f32>>,
    pub dirty: Vec<u32>,
    pub tables: Arc<Vec<f32>>,
    pub physics: Arc<Vec<f32>>,
    /// Where the bones are now, for particles that move with them: `HOLD` floats an emitter, then its points, four floats each.
    pub holds: Vec<f32>,
    /// Whether any run is of particle models.
    pub models: bool,
    pub slots: usize,
    pub runs: Vec<Run>,
    pub time: f32,
}

pub struct Pool {
    id: u64,
    version: u64,
    records: Arc<Vec<f32>>,
    /// When each slot's particle dies; free slots hold `f64::NEG_INFINITY`.
    deaths: Vec<f64>,
    runs_of: Vec<u32>,
    free: Vec<u32>,
    /// Each slot's group size when it starts a group's block of slots, else 0: a group dies together, and its whole
    /// block goes back to `free_blocks`.
    block_of: Vec<u32>,
    /// Blocks of slots let go, by group size.
    free_blocks: HashMap<u32, Vec<u32>>,
    generation: u32,
    last: Option<(Option<usize>, f64)>,
    runs: Vec<(usize, Blend, [f32; 2], Option<usize>)>,
    alive: Vec<usize>,
    reaches: Vec<f32>,
    /// Each drawn look of each kept emitter, by its table.
    tables_of: HashMap<(usize, usize), u32>,
    tables: Arc<Vec<f32>>,
    physics: Arc<Vec<f32>>,
    /// The emitters this pool keeps, by emitter.
    pub kept: Vec<bool>,
    /// The effects it was made for, to tell when it is someone else's.
    made_for: usize,
}

fn next_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Whether the pool keeps emitter `e`: one with a look that is drawn.
fn keeps(e: &Emitter, effects: &Effects) -> bool {
    e.looks.iter().any(|&l| effects.looks[l].left_out.is_none())
}

/// About the most a card of emitter `e` drawn with `look` reaches either side of its middle, in centimetres: its
/// largest size over its cycle and life, stretched as far as it may be.
fn reach(e: &Emitter, look: &Look) -> f32 {
    let life = (0..=16).map(|i| i as f32 / 16.0).fold(0.0f32, |most, f| {
        let size: f32 = look.size_life.iter().map(|c| c.at(f)).product();
        let xyz = look.size_xyz.as_ref().map_or(1.0, |xyz| xyz[0].at(f).max(xyz[1].at(f)));
        let stretch = e.stretch.as_ref().map_or(1.0, |c| c.at(f));
        most.max(size * xyz * stretch)
    });
    let stretch = if e.face == Face::Motion && e.stretch.is_none() { 3.0 } else { 1.0 };
    e.card * e.size.max().max(0.0) * e.life_size.as_ref().map_or(1.0, |c| c.max().max(0.0)) * look.size_range[1].max(look.size_range[0]) * life * stretch
}

/// How a particle is placed on its points, as `particle_pool` reads it.
fn placing(e: &Emitter) -> f32 {
    match e.shape {
        Shape::Point { .. } => 0.0,
        Shape::Line { .. } => 1.0,
        Shape::Sphere { .. } | Shape::Circle { .. } => 2.0,
    }
}

/// One emitter's look through a life: `SAMPLES` rows of `ROW` floats.
/// A look drawn by its own compiled shader has its graphs size, colour and fade each particle, so its table keeps only
/// what the emitter gives; a model emitter's look still draws it when the shader has no model vertex shader.
fn table(e: &Emitter, look: &Look) -> Vec<f32> {
    let neutral;
    let look = if look.shader.as_ref().is_some_and(|s| e.mesh.is_none() || s.0.mesh.is_ok()) {
        neutral = Look { lit: look.lit, ..Look::default() };
        &neutral
    } else {
        look
    };
    let mut out = Vec::with_capacity(SAMPLES * ROW);
    for i in 0..SAMPLES {
        let f = i as f32 / (SAMPLES - 1) as f32;
        let life_size = e.life_size.as_ref().map_or(1.0, |c| c.at(f));
        let size: f32 = look.size_life.iter().map(|c| c.at(f)).product();
        let [x, y] = match &look.size_xyz {
            Some(xyz) => [size * xyz[0].at(f), size * xyz[1].at(f)],
            None => [size, size],
        };
        let stretch = e.stretch.as_ref().map_or(1.0, |c| c.at(f).max(0.05));
        let (colour, fade) = sim::shade(look, f);
        let colour = sim::times(e.life_colour.as_ref().map_or([1.0; 4], |c| c.at(f)), colour);
        out.extend_from_slice(&[life_size, x, y, stretch]);
        out.extend_from_slice(&colour);
        let z = look.size_xyz.as_ref().map_or(size, |xyz| size * xyz[2].at(f));
        out.extend_from_slice(&[fade, z, 0.0, 0.0]);
    }
    out
}

impl Pool {
    pub fn new(effects: &Effects) -> Self {
        let kept: Vec<bool> = effects.emitters.iter().map(|e| keeps(e, effects)).collect();
        let mut tables = Vec::new();
        let mut tables_of = HashMap::new();
        for (ei, e) in effects.emitters.iter().enumerate().filter(|(ei, _)| kept[*ei]) {
            for &l in e.looks.iter().filter(|&&l| effects.looks[l].left_out.is_none()) {
                tables_of.insert((ei, l), (tables.len() / (SAMPLES * ROW)) as u32);
                tables.extend(table(e, &effects.looks[l]));
            }
        }
        let physics = effects.emitters.iter().flat_map(sim::physics).collect();
        Self {
            id: next_id(),
            version: 0,
            records: Arc::new(Vec::new()),
            deaths: Vec::new(),
            runs_of: Vec::new(),
            free: Vec::new(),
            block_of: Vec::new(),
            free_blocks: HashMap::new(),
            generation: 0,
            last: None,
            runs: Vec::new(),
            alive: Vec::new(),
            reaches: Vec::new(),
            tables_of,
            tables: Arc::new(tables),
            physics: Arc::new(physics),
            kept,
            made_for: effects as *const Effects as usize,
        }
    }

    /// Whether this pool was made for `effects`.
    pub fn is_for(&self, effects: &Effects) -> bool {
        self.made_for == effects as *const Effects as usize
    }

    /// Whether the pool keeps any emitter at all.
    pub fn is_empty(&self) -> bool {
        !self.kept.iter().any(|k| *k)
    }

    fn run(&mut self, look: usize, blend: Blend, cells: [f32; 2], model: Option<usize>, reach: f32) -> u32 {
        let key = (look, blend, cells, model);
        let at = match self.runs.iter().position(|r| *r == key) {
            Some(at) => at,
            None => {
                self.runs.push(key);
                self.alive.push(0);
                self.reaches.push(0.0);
                self.runs.len() - 1
            }
        };
        self.reaches[at] = self.reaches[at].max(reach);
        at as u32
    }

    fn slot(&mut self) -> Option<usize> {
        if let Some(slot) = self.free.pop() {
            return Some(slot as usize);
        }
        let slot = self.deaths.len();
        if slot >= MAX_SLOTS {
            return None;
        }
        self.grow(slot + 1);
        Some(slot)
    }

    fn grow(&mut self, slots: usize) {
        self.deaths.resize(slots, f64::NEG_INFINITY);
        self.runs_of.resize(slots, 0);
        self.block_of.resize(slots, 0);
        Arc::make_mut(&mut self.records).resize(slots * RECORD, 0.0);
    }

    /// The first of `group` slots side by side, starting at a multiple of `group`, as the engine's
    /// `ParticleGroupID` takes a group's members to lie; a single slot for a group of one.
    fn block(&mut self, group: u32) -> Option<usize> {
        if group <= 1 {
            return self.slot();
        }
        let first = match self.free_blocks.get_mut(&group).and_then(Vec::pop) {
            Some(first) => first as usize,
            None => {
                let end = self.deaths.len();
                let first = end.next_multiple_of(group as usize);
                if first + group as usize > MAX_SLOTS {
                    return None;
                }
                self.grow(first + group as usize);
                // The slots skipped to line the block up are free for single particles.
                self.free.extend((end..first).rev().map(|s| s as u32));
                first
            }
        };
        self.block_of[first] = group;
        Some(first)
    }

    /// Empties every slot.
    fn clear(&mut self) {
        // None are kept, so the blocks of groups line up again from the start.
        self.free.clear();
        self.free_blocks.clear();
        self.grow(0);
        self.alive.iter_mut().for_each(|n| *n = 0);
    }

    /// The pool at `clock`: particles whose life ended let go, those born since the last frame put in.
    pub fn update(&mut self, effects: &Effects, skeleton: &Skeleton, clock: &Clock, poses: &mut Poses) -> Frame {
        let now = clock.now;
        let clip_name = clock.clip.and_then(|c| skeleton.clips.get(c)).map(|c| c.name.as_str());
        let again = self.last.is_none_or(|(clip, then)| clip != clock.clip || now < then || now - then > LONGEST_STEP);
        let mut dirty: Vec<u32> = Vec::new();
        if again {
            self.clear();
        } else {
            let records = Arc::make_mut(&mut self.records);
            for (slot, death) in self.deaths.iter_mut().enumerate() {
                if *death != f64::NEG_INFINITY && *death <= now {
                    *death = f64::NEG_INFINITY;
                    records[slot * RECORD + 8] = 0.0;
                    self.alive[self.runs_of[slot] as usize] -= 1;
                    match self.block_of[slot] {
                        0 => {}
                        1 => self.free.push(slot as u32),
                        group => {
                            self.block_of[slot] = 0;
                            self.free_blocks.entry(group).or_default().push(slot as u32);
                        }
                    }
                    dirty.push(slot as u32);
                }
            }
        }
        let since = self.last.map(|(_, then)| then);
        let present = poses.at(skeleton, clock, now);
        let mut pts = Vec::new();
        for (ei, e) in effects.emitters.iter().enumerate() {
            if !self.kept[ei] {
                continue;
            }
            let longest = e.life[1].max(e.life[0]) as f64;
            // Births are asked for a step at a time, as frame by frame, so a busy emitter is not cut short when the
            // pool starts again.
            let from = if again { now - longest } else { since.unwrap_or(now) };
            let steps = ((now - from) / LONGEST_STEP).ceil().max(1.0) as usize;
            let born: Vec<(f64, u64, f32)> = (0..steps)
                .flat_map(|k| {
                    let (a, b) = (from + (now - from) * k as f64 / steps as f64, if k + 1 == steps { now } else { from + (now - from) * (k + 1) as f64 / steps as f64 });
                    let first = again && k == 0;
                    sim::births_between(e, ei, clock, clip_name, a, b).into_iter().filter(move |&(t, ..)| first || t > a)
                })
                .collect();
            for (t, id, phase) in born {
                let mut dice = Dice::new(&[id]);
                let life = sim::life_of(e, &mut dice);
                let age = (now - t) as f32;
                if !(0.0..life).contains(&age) {
                    continue;
                }
                let pose = if e.locked { present.clone() } else { poses.at(skeleton, clock, t) };
                // A group is born together and lives its first member's life (the engine's
                // `ComputeParticleLifetimeStateBroadcast`); each member rolls the rest of its own dice.
                let members: Vec<sim::Born> = (0..e.group.max(1))
                    .map(|k| if k == 0 { sim::born(e, &mut dice, phase, &pose, &mut pts) } else { sim::born(e, &mut Dice::new(&[id, k as u64]), phase, &pose, &mut pts) })
                    .collect();
                for &l in e.looks.iter().filter(|&&l| effects.looks[l].left_out.is_none()) {
                    let look = &effects.looks[l];
                    let run = self.run(l, e.blend.unwrap_or(look.blend), e.frames, e.mesh, reach(e, look));
                    let Some(first) = self.block(e.group) else { break };
                    if e.group <= 1 {
                        self.block_of[first] = 1;
                    }
                    for (k, b) in members.iter().enumerate() {
                        let slot = first + k;
                        self.generation = self.generation.wrapping_add(1).max(1);
                        let table = self.tables_of[&(ei, l)];
                        // One that moves with its bones keeps its lift where it starts, and its world velocity where it is sent.
                        let (start, sent) = if e.locked { (look.lift, b.recipe.world) } else { (sim::add(b.at, look.lift), b.v0) };
                        let size = e.card * b.size * (look.size_range[0] + (look.size_range[1] - look.size_range[0]) * b.size_luck);
                        let roll = b.roll + look.roll[0] + (look.roll[1] - look.roll[0]) * b.look_roll;
                        let variance = e.life_size.as_ref().map_or(0.0, |c| c.variance * b.size_luck_signed);
                        let face = match e.face {
                            Face::Camera => 0.0,
                            Face::Motion => 1.0,
                            Face::Ground => 2.0,
                        };
                        let rate = if e.frame_rate > 0.0 { e.frames[0] * e.frames[1] * e.frame_rate } else { 0.0 };
                        let flipbook = look.flipbook.map_or(0.0, |fl| fl[0] * fl[1]);
                        let stretches = (e.face == Face::Motion && e.stretch.is_none()) as u8 as f32;
                        let [x, y, z] = b.turned.unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
                        let r = &b.recipe;
                        let ([lx, ly, lz], [lc, la]) = r.local.map_or(([0.0; 3], [2.0, 0.0]), |(v, sent)| (v, sent.unwrap_or([2.0, 0.0])));
                        let [sc, sa] = r.sent.unwrap_or([2.0, 0.0]);
                        let record: [f32; RECORD] = [
                            start[0], start[1], start[2], t as f32,
                            sent[0], sent[1], sent[2], ei as f32,
                            life, size, roll, b.spin,
                            b.tint[0], b.tint[1], b.tint[2], b.tint[3],
                            table as f32, variance, b.seed, face,
                            rate, flipbook, e.card, run as f32,
                            f32::from_bits(self.generation), stretches, e.locked as u8 as f32, e.lock_flags as f32,
                            x[0], x[1], x[2], custom_flags(e, k as u32) as f32,
                            y[0], y[1], y[2], look.flipbook_play,
                            z[0], z[1], z[2], 0.0,
                            r.along, r.radius, r.speed, r.local.is_some() as u8 as f32,
                            r.side[0], r.side[1], r.side[2], 0.0,
                            r.offset[0], r.offset[1], r.offset[2], 0.0,
                            sc, sa, lc, la,
                            lx, ly, lz, 0.0,
                        ];
                        Arc::make_mut(&mut self.records)[slot * RECORD..(slot + 1) * RECORD].copy_from_slice(&record);
                        self.deaths[slot] = t + life as f64;
                        self.runs_of[slot] = run;
                        self.alive[run as usize] += 1;
                        dirty.push(slot as u32);
                    }
                }
            }
        }
        self.version += 1;
        self.last = Some((clock.clip, now));
        let mut first = 0;
        let runs = self
            .runs
            .iter()
            .zip(&self.alive)
            .zip(&self.reaches)
            .map(|((&(look, blend, cells, model), &count), &reach)| {
                let run = Run { look, blend, cells, model, reach, first, count };
                first += count;
                run
            })
            .collect();
        dirty.sort_unstable();
        dirty.dedup();
        let holds = holds(effects, &self.kept, &present, &mut pts);
        let models = self.runs.iter().zip(&self.alive).any(|(r, &n)| r.3.is_some() && n > 0);
        Frame { id: self.id, version: self.version, full: again, records: self.records.clone(), dirty, tables: self.tables.clone(), physics: self.physics.clone(), holds, models, slots: self.deaths.len(), runs, time: now as f32 }
    }
}

/// Where the bones of each kept emitter that moves with them are in `pose`: `HOLD` floats an emitter, then the points.
/// The custom flags (bit `n` for the engine's `CustomFlag<n>`) member `member` of its group is born with.
fn custom_flags(e: &Emitter, member: u32) -> u32 {
    e.group_flags.iter().filter(|&&(_, min, max)| (min..=max).contains(&member)).fold(0, |bits, &(flag, ..)| bits | 1 << flag)
}

fn holds(effects: &Effects, kept: &[bool], pose: &[Mat4], pts: &mut Vec<[f32; 3]>) -> Vec<f32> {
    let n = effects.emitters.len();
    let mut out = vec![0.0; n * HOLD];
    let mut points = Vec::new();
    for (ei, e) in effects.emitters.iter().enumerate().filter(|(ei, e)| kept[*ei] && e.locked) {
        sim::points_into(&e.anchor, pose, pts);
        let first = e.anchor.bones.first().and_then(|(b, _)| pose.get(*b));
        let rows = first.map_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], |m| [[m[0][0], m[0][1], m[0][2]], [m[1][0], m[1][1], m[1][2]], [m[2][0], m[2][1], m[2][2]]]);
        let hold = &mut out[ei * HOLD..(ei + 1) * HOLD];
        for (i, row) in rows.iter().enumerate() {
            hold[i * 4..i * 4 + 3].copy_from_slice(row);
        }
        hold[12..16].copy_from_slice(&[(points.len() / 4) as f32, pts.len() as f32, placing(e), 0.0]);
        for p in pts.iter() {
            points.extend_from_slice(&[p[0], p[1], p[2], 0.0]);
        }
    }
    out.extend(points);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parsers::effects::curve::Curve;
    use crate::ui::effects::spec::Count;
    use crate::ui::effects::{Anchor, When};

    /// Ten particles a second, each living half a second to a second, drawn with one look.
    fn effects() -> Effects {
        let e = Emitter { count: Count::Rate(Curve::constant(10.0)), continuous: true, cycle: 1.0, life: [0.5, 1.0], looks: vec![0], card: 10.0, size: Curve::constant(1.0), when: When::Always, anchor: Anchor { bones: vec![(0, [0.0; 3])] }, ..Emitter::default() };
        Effects { looks: vec![Look::default()], emitters: vec![e], ..Effects::default() }
    }

    fn skeleton() -> Skeleton {
        let ast = crate::parsers::model::ast::AstFile {
            header: crate::parsers::model::ast::Header { version: 12, num_bones: 1, unk1: 0, num_animations: 0, unk3: 0, unk4: 0, num_lights: 0 },
            bones: vec![crate::parsers::model::ast::Bone { sibling: None, child: None, transform: crate::parsers::model::pose::IDENTITY, unk1: Some(0), name: "root".into() }],
            lights: Vec::new(),
            animations: Vec::new(),
            bundle: None,
        };
        Skeleton::from_ast(&ast)
    }

    fn births_in(frame: &Frame) -> Vec<u32> {
        (0..frame.slots).filter(|s| frame.records[s * RECORD + 8] > 0.0).map(|s| frame.records[s * RECORD + 3].to_bits()).collect()
    }

    #[test]
    fn stepping_the_clock_keeps_the_particles_frame_would_draw() {
        let (effects, skeleton) = (effects(), skeleton());
        let mut pool = Pool::new(&effects);
        let mut poses = Poses::default();
        let clock = |now: f64| Clock { clip: None, length: 0.0, looping: false, now };
        let mut last = pool.update(&effects, &skeleton, &clock(5.0), &mut poses);
        assert!(last.full);
        for step in 1..=120 {
            last = pool.update(&effects, &skeleton, &clock(5.0 + step as f64 / 60.0), &mut poses);
            assert!(!last.full);
        }
        let mut kept = births_in(&last);
        kept.sort_unstable();
        // The same moment worked out at once, as a pool started there.
        let mut fresh = Pool::new(&effects);
        let mut again = births_in(&fresh.update(&effects, &skeleton, &clock(7.0), &mut Poses::default()));
        again.sort_unstable();
        assert_eq!(kept, again);
        let drawn = sim::frame(&effects, &skeleton, &clock(7.0), &mut Poses::default()).particles;
        assert_eq!(kept.len(), drawn);
        assert_eq!(last.runs.iter().map(|r| r.count).sum::<usize>(), drawn);
    }

    #[test]
    fn a_busy_emitter_started_afresh_keeps_what_stepping_keeps() {
        let mut effects = effects();
        effects.emitters[0].count = Count::Rate(Curve::constant(5000.0));
        let skeleton = skeleton();
        let clock = |now: f64| Clock { clip: None, length: 0.0, looping: false, now };
        let mut stepped = Pool::new(&effects);
        let mut poses = Poses::default();
        let mut last = stepped.update(&effects, &skeleton, &clock(5.0), &mut poses);
        for step in 1..=60 {
            last = stepped.update(&effects, &skeleton, &clock(5.0 + step as f64 / 60.0), &mut poses);
        }
        let mut kept = births_in(&last);
        kept.sort_unstable();
        let mut again = births_in(&Pool::new(&effects).update(&effects, &skeleton, &clock(6.0), &mut Poses::default()));
        again.sort_unstable();
        // More than the processor's cap on one emitter's births, and the same either way.
        assert!(kept.len() > 3000, "{} kept", kept.len());
        assert_eq!(kept, again);
    }

    #[test]
    fn a_group_is_born_side_by_side_and_lives_one_life() {
        let mut effects = effects();
        effects.emitters[0].group = 4;
        // `Condition_ParticleGroupID` as ball lightning's ribbons set it: custom flag 1 on the first member alone.
        effects.emitters[0].group_flags = vec![(1, 0, 0)];
        let skeleton = skeleton();
        let mut pool = Pool::new(&effects);
        let mut poses = Poses::default();
        let clock = |now: f64| Clock { clip: None, length: 0.0, looping: false, now };
        for step in 0..300 {
            let frame = pool.update(&effects, &skeleton, &clock(1.0 + step as f64 / 60.0), &mut poses);
            let live: Vec<usize> = (0..frame.slots).filter(|s| frame.records[s * RECORD + 8] > 0.0).collect();
            assert_eq!(live.len() % 4, 0, "{live:?}");
            for block in live.chunks(4) {
                assert_eq!(block[0] % 4, 0, "{live:?}");
                assert_eq!(block, [block[0], block[0] + 1, block[0] + 2, block[0] + 3]);
                let at = |s: usize, f: usize| frame.records[s * RECORD + f];
                assert!(block.iter().all(|&s| at(s, 3) == at(block[0], 3) && at(s, 8) == at(block[0], 8)), "born and dying together");
                assert_eq!(block.iter().map(|&s| at(s, 31)).collect::<Vec<_>>(), [2.0, 0.0, 0.0, 0.0]);
            }
        }
        // Ten groups a second living at most a second: blocks are reused, not laid ever further on.
        assert!(pool.deaths.len() <= 14 * 4, "{} slots", pool.deaths.len());
    }

    #[test]
    fn going_back_starts_again_and_dead_slots_are_reused() {
        let (effects, skeleton) = (effects(), skeleton());
        let mut pool = Pool::new(&effects);
        let mut poses = Poses::default();
        let clock = |now: f64| Clock { clip: None, length: 0.0, looping: false, now };
        for step in 0..600 {
            pool.update(&effects, &skeleton, &clock(1.0 + step as f64 / 60.0), &mut poses);
        }
        // Ten a second living at most a second: the slots stay about as many as live at once.
        assert!(pool.deaths.len() <= 14, "{} slots", pool.deaths.len());
        let back = pool.update(&effects, &skeleton, &clock(2.0), &mut poses);
        assert!(back.full);
    }

    #[test]
    fn a_table_runs_the_look_and_emitter_curves_over_a_life() {
        let mut e = effects().emitters.remove(0);
        e.stretch = Some(Curve::constant(2.0));
        let look = Look { alpha_life: Some(Curve::constant(0.5)), ..Default::default() };
        let t = table(&e, &look);
        assert_eq!(t.len(), SAMPLES * ROW);
        assert_eq!(&t[..4], &[1.0, 1.0, 1.0, 2.0]);
        assert_eq!(t[8], 0.5);
    }
}
