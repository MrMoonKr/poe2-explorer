//! Which skills, stances and clips play effects, found from the timelines alone, before any body is put together.

use crate::actions::Actions;
use crate::ui::effects::timeline::Timeline;
use crate::ui::object_viewer::Loader;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// Whether a timeline event makes an effect the viewer draws: a particle, a trail, an effect pack, an object hung on a bone, or one left in the world.
pub fn is_effect(event: &Value) -> bool {
    match event.get("type").and_then(Value::as_str) {
        Some("ParticleEffectEventType" | "TrailsEffectEventType" | "EffectPackEventType") => true,
        Some("AttachedAnimatedObjectEventType") => event.get("filename").and_then(Value::as_str).is_some_and(|f| f.to_ascii_lowercase().ends_with(".ao")),
        Some("AnimatedObjectEventType") => ["ao_type", "filename"].iter().filter_map(|k| event.get(*k).and_then(Value::as_str)).any(|f| f.to_ascii_lowercase().ends_with(".ao")),
        _ => false,
    }
}

/// Whether some animation of `timeline` that `pattern` names plays an effect.
pub fn plays_effects(timeline: &Timeline, pattern: &str) -> bool {
    timeline.animations.iter().filter(|a| crate::ui::effects::matches(pattern, &a.name)).any(|a| timeline.events(&a.name).into_iter().any(is_effect))
}

/// Reads each timeline once.
#[derive(Default)]
pub struct Timelines {
    read: HashMap<String, Option<Arc<Timeline>>>,
}

impl Timelines {
    pub fn get(&mut self, path: &str, loader: &mut Loader<'_>) -> Option<Arc<Timeline>> {
        let key = path.to_ascii_lowercase();
        if let Some(hit) = self.read.get(&key) {
            return hit.clone();
        }
        let timeline = Timeline::read(path, loader).map(Arc::new);
        self.read.insert(key, timeline.clone());
        timeline
    }
}

/// The stances, by label, in which action `animation` plays an effect.
pub fn stances_with_effects(actions: &Actions, animation: &str, timelines: &mut Timelines, loader: &mut Loader<'_>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for step in actions.resolve(animation) {
        let label = step.stance_label();
        let Some(path) = step.timeline.as_deref() else { continue };
        if out.contains(&label) {
            continue;
        }
        let Some(timeline) = timelines.get(path, loader) else { continue };
        if step.clips.iter().any(|c| plays_effects(&timeline, c)) {
            out.push(label);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_are_the_events_the_viewer_draws_on_the_body() {
        let event = |t: &str, f: &str| serde_json::json!({ "type": t, "filename": f });
        assert!(is_effect(&event("EffectPackEventType", "a.epk")));
        assert!(is_effect(&event("ParticleEffectEventType", "a.pet")));
        assert!(is_effect(&event("AttachedAnimatedObjectEventType", "Metadata/E/core.ao")));
        assert!(!is_effect(&event("SoundEventType", "a.ogg")));
        assert!(!is_effect(&event("AttachedAnimatedObjectEventType", "")));
        assert!(is_effect(&serde_json::json!({ "type": "AnimatedObjectEventType", "ao_type": "Metadata/E/muzzleFlash.ao" })));
    }

    #[test]
    fn a_clip_plays_effects_when_its_animation_or_one_it_inherits_from_names_one() {
        let doc = r#"version 2
{ "animations": [
    { "name": "FX_R", "client_events": [ { "id": 1, "type": "EffectPackEventType", "filename": "hand.epk" } ] },
    { "name": "arc_unarmed_01", "view": { "of": "x", "inherit_animation_events": [ "FX_R" ] } },
    { "name": "walk_unarmed_01", "client_events": [ { "id": 2, "type": "SoundEventType", "filename": "step.ogg" } ] }
] }"#;
        let mut loader = |_: &str| Some(doc.as_bytes().to_vec());
        let timeline = Timeline::read("t.atl", &mut loader).unwrap();
        assert!(plays_effects(&timeline, "arc_unarmed_01"));
        assert!(plays_effects(&timeline, "arc_*_01"));
        assert!(!plays_effects(&timeline, "walk_unarmed_01"));
        assert!(!plays_effects(&timeline, "missing_01"));
    }
}
