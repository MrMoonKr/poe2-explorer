//! The effects a scene's doodads play: every copy at its place, gathered into one set of effects on one skeleton, so
//! one pool keeps them all and the card sorts and draws them together.
//!
//! Each copy hangs the model's own bones (or, for a still model, its one bone at the origin) from a bone standing where
//! the scene places it, and takes its own copy of the model's emitters on those bones. An emitter's dice follow its
//! place in the list, so no two copies throw the same particles. A scene is not animated, so only the effects that
//! always run play, on the bind pose.

use super::DoodadSet;
use crate::parsers::model::pose::Skeleton;
use crate::ui::effects::pool::{self, Pool};
use crate::ui::effects::sim::{self, Clock, Poses};
use crate::ui::effects::{Effects, ParticleMesh, Shown, When};
use crate::ui::mesh_preview::MeshPreview;

/// At most this many emitters and trails play over a whole scene; the copies past it are left still.
const MAX_SCENE_EMITTERS: usize = 8192;

/// What one doodad model plays on each copy: its effects that always run, and the bones they play on.
pub struct DoodadEffects {
    pub effects: Effects,
    pub skeleton: Skeleton,
}

impl DoodadEffects {
    /// The effects of `object` that always run; `None` when none do.
    pub fn of(object: crate::ui::animated_object_viewer::AnimatedObject) -> Option<Self> {
        let (mut effects, skeleton) = (object.effects?, object.skeleton?);
        effects.emitters.retain(|e| matches!(e.when, When::Always));
        effects.trails.retain(|t| matches!(t.when, When::Always));
        (!effects.emitters.is_empty() || !effects.trails.is_empty()).then_some(Self { effects, skeleton })
    }
}

/// Every copy's effects as one set.
pub struct SceneEffects {
    pub effects: Effects,
    pub skeleton: Skeleton,
    /// Models with effects, and copies of them that play.
    pub models: usize,
    pub copies: usize,
    /// Copies left still, past `MAX_SCENE_EMITTERS`.
    pub still: usize,
}

impl SceneEffects {
    /// The effects of every copy of `sets` that has any; `None` when no doodad plays any.
    pub fn gather(sets: &[DoodadSet]) -> Option<Self> {
        let mut effects = Effects::default();
        let mut meshes: Vec<ParticleMesh> = Vec::new();
        let mut skeleton = Skeleton::default();
        let (mut models, mut copies, mut still) = (0, 0, 0);
        for set in sets {
            let Some(model) = &set.effects else { continue };
            if set.placed.is_empty() {
                continue;
            }
            models += 1;
            let (looks, firsts, notes) = (effects.looks.len(), meshes.len(), effects.notes.len());
            effects.looks.extend(model.effects.looks.iter().cloned());
            meshes.extend(model.effects.meshes.iter().cloned());
            effects.notes.extend(model.effects.notes.iter().cloned());
            let each = model.effects.emitters.len() + model.effects.trails.len();
            let name = set.path.rsplit('/').next().unwrap_or(&set.path);
            for (i, at) in set.placed.iter().enumerate() {
                if effects.emitters.len() + effects.trails.len() + each > MAX_SCENE_EMITTERS {
                    still += set.placed.len() - i;
                    break;
                }
                copies += 1;
                let socket = skeleton.attach(&format!("{name} {i}"), &model.skeleton, None, *at, &[]);
                let bone = |b: &mut (usize, [f32; 3])| b.0 += socket + 1;
                for e in &model.effects.emitters {
                    let mut e = e.clone();
                    e.note += notes;
                    e.looks.iter_mut().for_each(|l| *l += looks);
                    e.mesh = e.mesh.map(|m| m + firsts);
                    e.anchor.bones.iter_mut().for_each(bone);
                    effects.emitters.push(e);
                }
                for t in &model.effects.trails {
                    let mut t = t.clone();
                    t.note += notes;
                    t.look = t.look.map(|l| l + looks);
                    t.anchor.bones.iter_mut().for_each(bone);
                    effects.trails.push(t);
                }
            }
        }
        effects.meshes = meshes.into();
        (copies > 0).then_some(Self { effects, skeleton, models, copies, still })
    }
}

/// The scene's effects playing: the clock they run on, the particles the card keeps, and the moment on screen.
pub struct ScenePlay {
    pub on: bool,
    poses: Poses,
    pool: Option<Pool>,
    frame: Option<(Clock, sim::Frame, Option<pool::Frame>)>,
}

impl Default for ScenePlay {
    fn default() -> Self {
        Self { on: true, poses: Poses::default(), pool: None, frame: None }
    }
}

impl ScenePlay {
    /// The effects at this moment, worked out once a frame; `None` when they are off or there are none.
    pub fn shown<'a>(&'a mut self, ui: &egui::Ui, scene: Option<&'a SceneEffects>) -> Option<Shown<'a>> {
        let Some(scene) = scene.filter(|_| self.on) else {
            (self.pool, self.frame) = (None, None);
            return None;
        };
        ui.ctx().request_repaint();
        let clock = Clock { clip: None, length: 0.0, looping: false, now: ui.input(|i| i.time) };
        if self.frame.as_ref().is_none_or(|(known, ..)| *known != clock) {
            if !MeshPreview::flies(ui.ctx()) {
                self.pool = None;
            } else if self.pool.as_ref().is_none_or(|p| !p.is_for(&scene.effects)) {
                self.pool = Some(Pool::new(&scene.effects)).filter(|p| !p.is_empty());
            }
            let started = std::time::Instant::now();
            let kept = self.pool.as_ref().map_or(&[][..], |p| &p.kept[..]);
            let frame = sim::frame_without(&scene.effects, &scene.skeleton, &clock, &mut self.poses, kept);
            let pooled = self.pool.as_mut().map(|p| p.update(&scene.effects, &scene.skeleton, &clock, &mut self.poses));
            MeshPreview::note(ui.ctx(), "effects simulate", started.elapsed().as_secs_f64() * 1000.0);
            self.frame = Some((clock, frame, pooled));
        }
        let (_, frame, pool) = self.frame.as_ref()?;
        Some(Shown { frame, looks: &scene.effects.looks, meshes: &scene.effects.meshes, pool: pool.as_ref() })
    }

    /// How many particles are on screen, the card's and the processor's.
    pub fn particles(&self) -> usize {
        self.frame.as_ref().map_or(0, |(_, frame, pool)| frame.particles + pool.iter().flat_map(|p| &p.runs).map(|r| r.count).sum::<usize>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parsers::model::pose::{apply, IDENTITY};
    use crate::ui::effects::spec::Emitter;
    use crate::ui::effects::Anchor;
    use crate::ui::mesh_preview::MeshData;
    use std::sync::Arc;

    fn set(path: &str, placed: Vec<crate::parsers::model::pose::Mat4>, effects: Option<DoodadEffects>) -> DoodadSet {
        DoodadSet { path: path.to_string(), mesh: Arc::new(MeshData::bones(Vec::new(), Vec::new())), placed, effects: effects.map(Arc::new) }
    }

    fn at(x: f32, y: f32, turned: bool) -> crate::parsers::model::pose::Mat4 {
        let mut m = if turned { [[0.0, 1.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] } else { IDENTITY };
        m[3] = [x, y, 0.0, 1.0];
        m
    }

    #[test]
    fn every_copy_plays_its_own_emitters_where_the_scene_puts_it() {
        let effects = Effects { looks: vec![Default::default(), Default::default()], emitters: vec![Emitter { anchor: Anchor { bones: vec![(0, [10.0, 0.0, -5.0])] }, looks: vec![1], ..Emitter::default() }], ..Effects::default() };
        let lantern = DoodadEffects { effects, skeleton: crate::ui::animated_object_viewer::still_skeleton() };
        let other = Effects { looks: vec![Default::default()], emitters: vec![Emitter { anchor: Anchor { bones: vec![(0, [0.0; 3])] }, looks: vec![0], ..Emitter::default() }], ..Effects::default() };
        let torch = DoodadEffects { effects: other, skeleton: crate::ui::animated_object_viewer::still_skeleton() };
        let sets = [set("a/rock.ao", vec![at(1.0, 1.0, false)], None), set("a/lantern.ao", vec![at(100.0, 0.0, false), at(0.0, 200.0, true)], Some(lantern)), set("a/torch.ao", vec![at(-50.0, 0.0, false)], Some(torch))];
        let scene = SceneEffects::gather(&sets).unwrap();
        assert_eq!((scene.models, scene.copies, scene.still), (2, 3, 0));
        assert_eq!(scene.effects.emitters.len(), 3);
        assert_eq!(scene.effects.looks.len(), 3);
        let pose = scene.skeleton.pose(None, 0.0);
        let point = |e: &Emitter| {
            let (bone, offset) = e.anchor.bones[0];
            apply(&pose[bone], offset)
        };
        let close = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-4);
        // The lantern's point, ten along and five up, on a copy standing still and on one turned a quarter round.
        assert!(close(point(&scene.effects.emitters[0]), [110.0, 0.0, -5.0]), "{:?}", point(&scene.effects.emitters[0]));
        assert!(close(point(&scene.effects.emitters[1]), [0.0, 210.0, -5.0]), "{:?}", point(&scene.effects.emitters[1]));
        assert!(close(point(&scene.effects.emitters[2]), [-50.0, 0.0, 0.0]));
        // Each copy draws with its own model's looks, after the models before it.
        assert_eq!(scene.effects.emitters.iter().map(|e| e.looks[0]).collect::<Vec<_>>(), [1, 1, 2]);
    }

    #[test]
    fn a_scene_past_its_emitters_leaves_the_last_copies_still() {
        let effects = Effects { looks: vec![Default::default()], emitters: vec![Emitter { anchor: Anchor { bones: vec![(0, [0.0; 3])] }, looks: vec![0], ..Emitter::default() }; 4], ..Effects::default() };
        let model = DoodadEffects { effects, skeleton: crate::ui::animated_object_viewer::still_skeleton() };
        let copies = MAX_SCENE_EMITTERS / 4 + 10;
        let scene = SceneEffects::gather(&[set("a/lamp.ao", (0..copies).map(|i| at(i as f32, 0.0, false)).collect(), Some(model))]).unwrap();
        assert_eq!(scene.effects.emitters.len(), MAX_SCENE_EMITTERS);
        assert_eq!((scene.copies, scene.still), (MAX_SCENE_EMITTERS / 4, 10));
    }

    #[test]
    fn nothing_gathers_where_no_doodad_plays() {
        assert!(SceneEffects::gather(&[set("a/rock.ao", vec![IDENTITY], None)]).is_none());
    }
}
