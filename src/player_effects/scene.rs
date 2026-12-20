//! A class's body playing one skill's action, with the effects its timelines name.

use crate::actions::{self, Action};
use crate::catalog::Class;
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
}

impl Scene {
    /// The class's body playing `actions`, steps of the class's action `animation`, holding `held` as `(role, socket, object)`.
    pub fn load(class: &Class, animation: &str, actions: Vec<Action>, held: Vec<(&'static str, String, String)>, loader: &mut Loader<'_>) -> Self {
        let fail = |actions, problem: String| Self { actions, object: None, played: Vec::new(), problem: Some(problem) };
        if actions.is_empty() {
            return fail(actions, format!("{} gives no action {}", class.actions, animation));
        }
        if !actions.iter().any(|a| a.timeline.is_some() && !a.clips.is_empty()) {
            return fail(actions, format!("action {} names no timeline", animation));
        }
        let act = actions::act_file(&class.object, &actions).into_bytes();
        let mut served = |p: &str| if p.eq_ignore_ascii_case(SKILL_ACT) { Some(act.clone()) } else { loader(p) };
        let carried = Carried { variety: None, items: held, acts: vec![SKILL_ACT.to_string()] };
        let Some(object) = AnimatedObject::load_carrying(&class.object, Some(&carried), &mut served) else {
            return fail(actions, format!("{} could not be put together", class.object));
        };
        let Some(skeleton) = object.skeleton.as_ref() else {
            return Self { actions, object: Some(object), played: Vec::new(), problem: Some(format!("{} has no skeleton", class.object)) };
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
        Self { actions, object: Some(object), played, problem }
    }
}
