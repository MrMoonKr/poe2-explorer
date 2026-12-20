//! A class's body playing one skill's action, with the effects its timelines name.

use crate::actions::{self, Action};
use crate::catalog::Class;
use crate::projectile::{self, Flight, Projectile};
use crate::ui::animated_object_viewer::{AnimatedObject, Carried};
use crate::ui::object_viewer::Loader;

/// Where the action file made for the skill is served from: no file of the game's.
const SKILL_ACT: &str = "player-effects/skill.act";

/// One clip the action plays that the body has, and the step of the action that names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Played {
    pub clip: usize,
    pub action: usize,
}

/// What one skill on one class came to.
pub struct Scene {
    pub actions: Vec<Action>,
    pub object: Option<AnimatedObject>,
    /// The clips of the object the action plays, in the order its steps name them.
    pub played: Vec<Played>,
    pub problem: Option<String>,
    /// The flights of the projectile the scene was asked to fire, one for each clip it lets go in.
    pub flights: Vec<Flight>,
}

impl Scene {
    /// The class's body playing `actions`, steps of the class's action `animation`, holding `held` as `(role, socket, object)`.
    /// When `fired` is given, each clip lets it go and it flies on ahead.
    pub fn load(class: &Class, animation: &str, actions: Vec<Action>, held: Vec<(&'static str, String, String)>, fired: Option<&Projectile>, loader: &mut Loader<'_>) -> Self {
        let fail = |actions, problem: String| Self { actions, object: None, played: Vec::new(), problem: Some(problem), flights: Vec::new() };
        if actions.is_empty() {
            return fail(actions, format!("{} gives no action {}", class.actions, animation));
        }
        if !actions.iter().any(|a| a.timeline.is_some() && !a.clips.is_empty()) {
            return fail(actions, format!("action {} names no timeline", animation));
        }
        let act = actions::act_file(&class.object, &actions).into_bytes();
        // Each timeline the action names, served with the projectile's flight in the clips it plays.
        let mut timelines: Vec<(String, Vec<u8>)> = Vec::new();
        let mut flights: Vec<Flight> = Vec::new();
        if let Some(fired) = fired {
            let mut paths: Vec<String> = Vec::new();
            for action in &actions {
                if let Some(path) = &action.timeline {
                    let path = crate::ui::links::normalize(path);
                    if !paths.iter().any(|p| p.eq_ignore_ascii_case(&path)) {
                        paths.push(path);
                    }
                }
            }
            for path in paths {
                let timeline = projectile::Timeline::read(&path, loader);
                let mut own: Vec<Flight> = Vec::new();
                for action in actions.iter().filter(|a| a.timeline.as_deref().is_some_and(|t| crate::ui::links::normalize(t).eq_ignore_ascii_case(&path))) {
                    for pattern in &action.clips {
                        for name in timeline.names(pattern) {
                            if !own.iter().chain(&flights).any(|f| f.clip.eq_ignore_ascii_case(&name)) {
                                own.push(Flight::of(&timeline, &name, fired));
                            }
                        }
                    }
                }
                if let Some(bytes) = projectile::served_timeline(&timeline, &own, fired) {
                    timelines.push((path, bytes));
                    flights.extend(own);
                }
            }
        }
        let mut served = |p: &str| {
            if p.eq_ignore_ascii_case(SKILL_ACT) {
                return Some(act.clone());
            }
            let normal = crate::ui::links::normalize(p);
            match timelines.iter().find(|(t, _)| t.eq_ignore_ascii_case(&normal)) {
                Some((_, bytes)) => Some(bytes.clone()),
                None => loader(p),
            }
        };
        let carried = Carried { variety: None, items: held, acts: vec![SKILL_ACT.to_string()] };
        let Some(mut object) = AnimatedObject::load_carrying(&class.object, Some(&carried), &mut served) else {
            return fail(actions, format!("{} could not be put together", class.object));
        };
        let model = fired.filter(|_| !flights.is_empty()).and_then(|f| projectile::Model::load(f, &mut served));
        if let Some(skeleton) = object.skeleton.as_mut() {
            projectile::fly(skeleton, object.effects.as_mut(), &mut object.mesh, model, &flights);
        }
        let Some(skeleton) = object.skeleton.as_ref() else {
            return Self { actions, object: Some(object), played: Vec::new(), problem: Some(format!("{} has no skeleton", class.object)), flights };
        };
        let mut played: Vec<Played> = Vec::new();
        for (a, action) in actions.iter().enumerate().filter(|(_, a)| a.timeline.is_some()) {
            for pattern in &action.clips {
                for (clip, c) in skeleton.clips.iter().enumerate() {
                    if crate::ui::effects::matches(pattern, &c.name) && !played.iter().any(|p| p.clip == clip) {
                        played.push(Played { clip, action: a });
                    }
                }
            }
        }
        let problem = played.is_empty().then(|| "no rig the timelines name has the action's clips".to_string());
        Self { actions, object: Some(object), played, problem, flights }
    }
}
