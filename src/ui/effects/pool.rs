//! Particles the graphics card keeps from frame to frame, as the game's GPU particles do.
//!
//! The processor works out each particle once, when it is born: where it starts, how it is sent and what its dice give,
//! written into a slot of the pool as `RECORD` floats. The card keeps where each particle is and how fast it goes, flies
//! it on by however long passed since it last did, and works out its size, colour and fade from its age through tables of
//! its emitter's and look's life curves, `SAMPLES` samples each. When a particle's life ends the processor empties its slot.
//!
//! A clock that goes back, jumps ahead or changes clip starts the pool again from the particles alive at that moment,
//! each worked out from its birth as `sim::frame` would, and the card flies each from its birth to now once.
//! A model particle, one that moves with its bone, and the trails stay with `sim::frame`.

use super::look::{Blend, Look};
use super::sim::{self, Clock, Dice, Poses};
use super::spec::{Emitter, Face};
use super::Effects;
use crate::parsers::model::pose::Skeleton;
use std::collections::HashMap;
use std::sync::Arc;

/// Floats a slot takes: where it starts and when it was born, how it was sent and its emitter, its life, size, roll
/// and spin, its tint, its table, size variance, seed and facing, its atlas, cells and run, then its generation and stretch.
pub const RECORD: usize = 28;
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
    generation: u32,
    last: Option<(Option<usize>, f64)>,
    runs: Vec<(usize, Blend, [f32; 2])>,
    alive: Vec<usize>,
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

/// Whether the pool keeps emitter `e`: a card emitter whose particles leave their bone once born.
fn keeps(e: &Emitter, effects: &Effects) -> bool {
    !e.locked && e.mesh.is_none() && e.looks.iter().any(|&l| effects.looks[l].left_out.is_none())
}

/// One emitter's look through a life: `SAMPLES` rows of `ROW` floats.
fn table(e: &Emitter, look: &Look) -> Vec<f32> {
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
        out.extend_from_slice(&[fade, 0.0, 0.0, 0.0]);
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
            generation: 0,
            last: None,
            runs: Vec::new(),
            alive: Vec::new(),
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

    fn run(&mut self, look: usize, blend: Blend, cells: [f32; 2]) -> u32 {
        let key = (look, blend, cells);
        match self.runs.iter().position(|r| *r == key) {
            Some(at) => at as u32,
            None => {
                self.runs.push(key);
                self.alive.push(0);
                (self.runs.len() - 1) as u32
            }
        }
    }

    fn slot(&mut self) -> Option<usize> {
        if let Some(slot) = self.free.pop() {
            return Some(slot as usize);
        }
        let slot = self.deaths.len();
        if slot >= MAX_SLOTS {
            return None;
        }
        self.deaths.push(f64::NEG_INFINITY);
        self.runs_of.push(0);
        Arc::make_mut(&mut self.records).resize((slot + 1) * RECORD, 0.0);
        Some(slot)
    }

    /// Empties every slot.
    fn clear(&mut self) {
        let slots = self.deaths.len();
        self.free = (0..slots as u32).rev().collect();
        self.deaths.iter_mut().for_each(|d| *d = f64::NEG_INFINITY);
        Arc::make_mut(&mut self.records).iter_mut().for_each(|v| *v = 0.0);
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
                    self.free.push(slot as u32);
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
            let from = if again { now - longest } else { since.unwrap_or(now) };
            for (t, id, phase) in sim::births_between(e, ei, clock, clip_name, from, now) {
                if !again && since.is_some_and(|then| t <= then) {
                    continue;
                }
                let mut dice = Dice::new(&[id]);
                let life = sim::life_of(e, &mut dice);
                let age = (now - t) as f32;
                if !(0.0..life).contains(&age) {
                    continue;
                }
                let pose = if e.locked { present.clone() } else { poses.at(skeleton, clock, t) };
                let b = sim::born(e, &mut dice, phase, &pose, &mut pts);
                for &l in e.looks.iter().filter(|&&l| effects.looks[l].left_out.is_none()) {
                    let look = &effects.looks[l];
                    let run = self.run(l, e.blend.unwrap_or(look.blend), e.frames);
                    let Some(slot) = self.slot() else { break };
                    self.generation = self.generation.wrapping_add(1).max(1);
                    let table = self.tables_of[&(ei, l)];
                    let start = sim::add(b.at, look.lift);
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
                    let record: [f32; RECORD] = [
                        start[0], start[1], start[2], t as f32,
                        b.v0[0], b.v0[1], b.v0[2], ei as f32,
                        life, size, roll, b.spin,
                        b.tint[0], b.tint[1], b.tint[2], b.tint[3],
                        table as f32, variance, b.seed, face,
                        rate, flipbook, 0.0, run as f32,
                        f32::from_bits(self.generation), stretches, 0.0, 0.0,
                    ];
                    Arc::make_mut(&mut self.records)[slot * RECORD..(slot + 1) * RECORD].copy_from_slice(&record);
                    self.deaths[slot] = t + life as f64;
                    self.runs_of[slot] = run;
                    self.alive[run as usize] += 1;
                    dirty.push(slot as u32);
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
            .map(|(&(look, blend, cells), &count)| {
                let run = Run { look, blend, cells, first, count };
                first += count;
                run
            })
            .collect();
        dirty.sort_unstable();
        dirty.dedup();
        Frame { id: self.id, version: self.version, full: again, records: self.records.clone(), dirty, tables: self.tables.clone(), physics: self.physics.clone(), slots: self.deaths.len(), runs, time: now as f32 }
    }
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
