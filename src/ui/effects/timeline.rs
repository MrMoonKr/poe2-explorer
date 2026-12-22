//! `.atl` timelines: the client events an action's clip plays, named from an `.act` file.
//!
//! An `.act` line such as `Emerge = "emerge_01" timeline "Metadata/T/x.atl";` plays clip `emerge_01`
//! with the events of the timeline's animation of the same name. A timeline may extend another: its
//! animations then add events to the parent's of the same name, replace those with the same id, and
//! take away those marked `delete`. An animation that is a `view` of another and has no client events
//! of its own plays that one's, and a view may also take on the events of the animations it names in
//! `inherit_animation_events`, its own coming first and putting by those of the same id.

use crate::parsers::object_dsl::Component;
use crate::ui::animated_object_viewer::chain;
use crate::ui::links;
use crate::ui::object_viewer::Loader;
use serde_json::Value;

/// How many timelines one timeline may extend through.
const MAX_EXTENDS: usize = 8;
/// How many views one animation may be followed through.
const MAX_VIEWS: usize = 8;

/// One animation of a timeline: the clip it views, if any, and its client events.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Animation {
    pub name: String,
    pub view_of: Option<String>,
    /// The animations whose events this one takes on as well.
    pub inherits: Vec<String>,
    /// `None` when the animation gives no client events of its own.
    pub client_events: Option<Vec<Value>>,
}

/// A timeline read with every timeline it extends folded in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Timeline {
    pub animations: Vec<Animation>,
    /// The skeleton file whose clips the animations are, the nearest timeline's.
    pub skeleton: Option<String>,
}

fn id_of(event: &Value) -> Option<u64> {
    event.get("id").and_then(Value::as_u64)
}

impl Timeline {
    /// The JSON document of an `.atl`, after its `version` line.
    pub fn document(text: &str) -> Option<Value> {
        let (_, body) = crate::parsers::utils::split_json_body(text)?;
        serde_json::from_str(body).ok().or_else(|| serde_json::from_str(&crate::parsers::utils::remove_trailing_commas(body)).ok())
    }

    /// Lays `doc`'s animations over this timeline's.
    fn lay(&mut self, doc: &Value) {
        if let Some(skeleton) = ["override_skeleton", "skeleton"].iter().find_map(|k| doc.get(*k).and_then(Value::as_str)).filter(|s| !s.is_empty()) {
            self.skeleton = Some(links::normalize(skeleton));
        }
        for anim in doc.get("animations").and_then(Value::as_array).into_iter().flatten() {
            let Some(name) = anim.get("name").and_then(Value::as_str) else { continue };
            let view_of = anim.pointer("/view/of").and_then(Value::as_str).map(str::to_string);
            let inherits: Option<Vec<String>> = anim.pointer("/view/inherit_animation_events").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect());
            let own = anim.get("client_events").and_then(Value::as_array);
            let at = match self.animations.iter().position(|a| a.name.eq_ignore_ascii_case(name)) {
                Some(at) => at,
                None => {
                    self.animations.push(Animation { name: name.to_string(), ..Animation::default() });
                    self.animations.len() - 1
                }
            };
            let animation = &mut self.animations[at];
            if view_of.is_some() {
                animation.view_of = view_of;
            }
            if let Some(inherits) = inherits {
                animation.inherits = inherits;
            }
            let Some(own) = own else { continue };
            let events = animation.client_events.get_or_insert_with(Vec::new);
            for event in own {
                let id = id_of(event);
                let same = |e: &Value| id.is_some() && id_of(e) == id;
                if event.get("delete").and_then(Value::as_bool).unwrap_or(false) {
                    events.retain(|e| !same(e));
                } else if let Some(old) = events.iter_mut().find(|e| same(e)) {
                    *old = event.clone();
                } else {
                    events.push(event.clone());
                }
            }
        }
    }

    /// The timeline at `path`, with what it extends laid down first; `None` when it cannot be read.
    pub fn read(path: &str, loader: &mut Loader<'_>) -> Option<Self> {
        let mut docs = Vec::new();
        let mut next = Some(links::normalize(path));
        while let Some(path) = next.take().filter(|_| docs.len() <= MAX_EXTENDS) {
            let Some(doc) = loader(&path).and_then(|b| Self::document(&crate::parsers::utils::decode_text_lossy(&b))) else { break };
            next = doc.get("extends").and_then(Value::as_str).map(links::normalize);
            docs.push(doc);
        }
        if docs.is_empty() {
            return None;
        }
        let mut timeline = Timeline::default();
        for doc in docs.iter().rev() {
            timeline.lay(doc);
        }
        Some(timeline)
    }

    /// The clip animation `name` views, through views of views; `None` when it views none.
    pub fn viewed(&self, name: &str) -> Option<&str> {
        let mut name = name;
        let mut found = None;
        for _ in 0..=MAX_VIEWS {
            match self.animations.iter().find(|a| a.name.eq_ignore_ascii_case(name)).and_then(|a| a.view_of.as_deref()) {
                Some(of) => {
                    found = Some(of);
                    name = of;
                }
                None => break,
            }
        }
        found
    }

    /// The client events clip `name` plays: its animation's own, else those of the animation it views, then those of the animations it inherits from that it does not put by.
    pub fn events(&self, name: &str) -> Vec<&Value> {
        let mut out = Vec::new();
        self.gather(name, 0, &mut Vec::new(), &mut out);
        out
    }

    fn gather<'t>(&'t self, name: &str, depth: usize, seen: &mut Vec<String>, out: &mut Vec<&'t Value>) {
        if depth > MAX_VIEWS || seen.iter().any(|s| s.eq_ignore_ascii_case(name)) {
            return;
        }
        seen.push(name.to_string());
        let Some(animation) = self.animations.iter().find(|a| a.name.eq_ignore_ascii_case(name)) else { return };
        match (&animation.client_events, &animation.view_of) {
            (Some(events), _) => {
                for event in events {
                    if id_of(event).is_none() || !out.iter().any(|e| id_of(e) == id_of(event)) {
                        out.push(event);
                    }
                }
            }
            (None, Some(of)) => self.gather(of, depth + 1, seen, out),
            (None, None) => {}
        }
        for other in &animation.inherits {
            self.gather(other, depth + 1, seen, out);
        }
    }
}

/// The quoted strings of an `.act` line, and the bare words between them, in order.
fn words(value: &str) -> Vec<(bool, &str)> {
    let mut out = Vec::new();
    for (i, part) in value.split('"').enumerate() {
        if i % 2 == 1 {
            out.push((true, part));
        } else {
            out.extend(part.split(|c: char| c.is_whitespace() || c == ';').filter(|w| !w.is_empty()).map(|w| (false, w)));
        }
    }
    out
}

/// The clips an action line plays, as names that may hold `*`, and the timeline it names, if it names one.
///
/// The clip list is comma separated, and each clip may be followed by `: key = value` options on lines of their own.
fn action(value: &str) -> Option<(Vec<String>, String)> {
    let words = words(value);
    let clips = words.first().filter(|(quoted, _)| *quoted)?.1;
    let at = words.iter().position(|w| *w == (false, "timeline"))?;
    let timeline = words.get(at + 1).filter(|(quoted, _)| *quoted)?.1;
    let clips = clips.split(',').filter_map(|c| c.split(|c: char| c.is_whitespace() || c == ':').find(|w| !w.is_empty())).map(str::to_string).collect();
    Some((clips, timeline.to_string()))
}

fn actions(component: &Component, out: &mut Vec<(String, String)>) {
    for prop in &component.props {
        let Some((clips, timeline)) = action(&prop.value) else { continue };
        for clip in clips {
            if !out.iter().any(|(c, t)| c.eq_ignore_ascii_case(&clip) && t.eq_ignore_ascii_case(&timeline)) {
                out.push((clip, timeline.clone()));
            }
        }
    }
    for child in &component.children {
        actions(child, out);
    }
}

/// Whether a timeline is a variant one item or cosmetic plays in place of the usual one.
fn is_variant(timeline: &str) -> bool {
    let lower = timeline.to_ascii_lowercase().replace('\\', "/");
    ["/uniques/", "/microtransactions/"].iter().any(|v| lower.contains(v))
}

/// Whether an action file is the players' own, whose hundreds of actions a monster on the same rig does not take up.
fn is_players(act: &str) -> bool {
    act.to_ascii_lowercase().replace('\\', "/").starts_with("metadata/characters/")
}

/// Every `(clip, timeline)` the action files `acts` and their parents name, in every stance: each file before its parents and each block's own actions before its stances', so that the first a clip matches is the one that holds. The players' action files, as parents of another's, and the timelines of item and cosmetic variants are left out.
pub fn clips_with_timelines(acts: &[String], loader: &mut Loader<'_>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for act in acts {
        let own = !is_players(act);
        for (path, doc) in chain(&links::normalize(act), loader).iter().rev() {
            if own && is_players(path) {
                continue;
            }
            // Actions sit in an `animated_object` block, or in blocks named by a quoted stance.
            for component in &doc.components {
                actions(component, &mut out);
            }
        }
    }
    out.retain(|(_, timeline)| !is_variant(timeline));
    out
}

/// Each action the action files `acts` and their parents name (`Melee`, `SpellProjectile`), with the clips it plays, which may hold `*`.
/// The first a file names holds, each file before its parents; an action given as `@Other` plays what `Other` does.
pub fn action_clips(acts: &[String], loader: &mut Loader<'_>) -> Vec<(String, Vec<String>)> {
    let mut raw: Vec<(String, String)> = Vec::new();
    for act in acts {
        let own = !is_players(act);
        for (path, doc) in chain(&links::normalize(act), loader).iter().rev() {
            if own && is_players(path) {
                continue;
            }
            for component in &doc.components {
                named_actions(component, &mut raw);
            }
        }
    }
    let clips_of = |value: &str| -> Vec<String> {
        // A lone quoted value comes without its quotes; one with a timeline keeps them.
        let list = match words(value).first() {
            Some((_, first)) => first.to_string(),
            None => return Vec::new(),
        };
        list.split(',').filter_map(|c| c.split(|c: char| c.is_whitespace() || c == ':').find(|w| !w.is_empty())).map(str::to_string).collect()
    };
    let find = |name: &str| raw.iter().find(|(a, _)| a.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str());
    raw.iter()
        .map(|(action, value)| {
            let mut value = value.as_str();
            for _ in 0..MAX_VIEWS {
                match value.trim().strip_prefix('@').and_then(|other| find(other.trim_matches(|c: char| c == '"' || c == ';' || c.is_whitespace()))) {
                    Some(next) => value = next,
                    None => break,
                }
            }
            (action.clone(), if value.trim().starts_with('@') { Vec::new() } else { clips_of(value) })
        })
        .collect()
}

fn named_actions(component: &Component, out: &mut Vec<(String, String)>) {
    for prop in &component.props {
        let starts_upper = prop.key.chars().next().is_some_and(|c| c.is_ascii_uppercase());
        if starts_upper && !out.iter().any(|(a, _)| a.eq_ignore_ascii_case(&prop.key)) {
            out.push((prop.key.clone(), prop.value.clone()));
        }
    }
    for child in &component.children {
        named_actions(child, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_line_names_its_clips_and_timeline() {
        assert_eq!(action(r#""emerge_01" timeline "Metadata/T/x.atl""#), Some((vec!["emerge_01".to_string()], "Metadata/T/x.atl".to_string())));
        assert_eq!(action(r#""a_01, a_02" effect_detached "M/s.ao" "release" timeline "M/t.atl";"#).map(|a| a.0), Some(vec!["a_01".to_string(), "a_02".to_string()]));
        assert_eq!(action(r#""idle_01""#), None);
        let run = "\"\n\t\twalk_*_01\n\t\t\t: speed = 222\n\t\t\t: max_speed = 275,\n\t\tjog_*_01\n\t\t\t: speed = 333.\n\t\" timeline \"M/b.atl\" tag Base;";
        assert_eq!(action(run).map(|a| a.0), Some(vec!["walk_*_01".to_string(), "jog_*_01".to_string()]));
    }

    #[test]
    fn actions_name_their_clips_and_follow_aliases() {
        let act = "animated_object \"M/a.ao\"\n{\n\tmovement_speed 97.82\n\tIdle = \"idle_01\";\n\tMelee = \"attack_01, attack_02\" timeline \"M/t.atl\";\n\tTaunt = \"@Idle\";\n\tDeathLeft = \"@Nothing\";\n}\n";
        let mut loader = |p: &str| (p == "M/a.act").then(|| act.as_bytes().to_vec());
        let clips = action_clips(&["M/a.act".to_string()], &mut loader);
        let of = |name: &str| clips.iter().find(|(a, _)| a == name).map(|(_, c)| c.clone());
        assert_eq!(of("Idle"), Some(vec!["idle_01".to_string()]));
        assert_eq!(of("Melee"), Some(vec!["attack_01".to_string(), "attack_02".to_string()]));
        assert_eq!(of("Taunt"), Some(vec!["idle_01".to_string()]));
        assert_eq!(of("DeathLeft"), Some(Vec::new()));
        assert_eq!(of("movement_speed"), None);
    }

    #[test]
    fn variants_and_the_players_actions_are_told_apart() {
        assert!(is_variant("Metadata/Characters/Timelines/uniques/shankgonne/shankgonnedodge.atl"));
        assert!(is_variant("Metadata/Characters/Timelines/spell_mortar/microtransactions/bone_cone_bloodmage.atl"));
        assert!(!is_variant("Metadata/Characters/Timelines/companions/chayula_clone.atl"));
        assert!(is_players("Metadata/Characters/Character.act"));
        assert!(!is_players("Metadata/Monsters/Companions/ChayulaClone/ChayulaClone.act"));
    }

    #[test]
    fn an_act_names_timelines_in_every_stance() {
        let doc = crate::parsers::object_dsl::parse("animated_object \"M/X.ao\"\n{\n\tIdle = \"idle_01\";\n\tEmerge = \"e_01\" timeline \"M/t.atl\";\n\tstance A\n\t{\n\t\tEmerge = \"e_01\" timeline \"M/t.atl\";\n\t\tDeath = \"d_01\" timeline \"M/u.atl\";\n\t}\n}\n");
        let mut out = Vec::new();
        actions(&doc.components[0], &mut out);
        assert_eq!(out, vec![("e_01".to_string(), "M/t.atl".to_string()), ("d_01".to_string(), "M/u.atl".to_string())]);
    }

    #[test]
    fn a_timeline_lays_its_events_over_what_it_extends_and_views_borrow_them() {
        let base = Timeline::document("version 2\n{\n\t\"animations\": [\n\t\t{ \"name\": \"cast\", \"client_events\": [ { \"id\": 1, \"type\": \"EffectPackEventType\", \"filename\": \"a.epk\" }, { \"id\": 2, \"type\": \"EffectPackEventType\", \"filename\": \"b.epk\" }, ] },\n\t\t{ \"name\": \"cast_fast\", \"view\": { \"of\": \"cast\" } }\n\t]\n}\n").unwrap();
        let skin = Timeline::document("version 2\n{ \"extends\": \"base.atl\", \"animations\": [ { \"name\": \"Cast\", \"client_events\": [ { \"id\": 1, \"delete\": true }, { \"id\": 2, \"type\": \"EffectPackEventType\", \"filename\": \"c.epk\" }, { \"id\": 3, \"type\": \"ParticleEffectEventType\", \"filename\": \"d.pet\" } ] } ] }").unwrap();
        let docs = [("base.atl", base), ("skin.atl", skin)];
        let mut loader = |p: &str| docs.iter().find(|(n, _)| p.eq_ignore_ascii_case(n)).map(|(_, d)| format!("version 2\n{}", d).into_bytes());
        let timeline = Timeline::read("skin.atl", &mut loader).unwrap();
        let files = |clip: &str| timeline.events(clip).iter().filter_map(|e| e.get("filename").and_then(Value::as_str)).collect::<Vec<_>>();
        assert_eq!(files("cast"), vec!["c.epk", "d.pet"]);
        assert_eq!(files("cast_fast"), vec!["c.epk", "d.pet"]);
        assert!(files("walk").is_empty());
        assert_eq!(timeline.viewed("cast_fast"), Some("cast"));
        assert_eq!(timeline.viewed("cast"), None);
    }

    #[test]
    fn a_view_takes_on_the_events_of_the_animations_it_inherits_from() {
        let doc = Timeline::document(r#"version 2
{ "animations": [
    { "name": "FX_base_R", "view": { "of": "cast_2h_01" }, "client_events": [ { "id": 1, "type": "EffectPackEventType", "filename": "hand.epk" }, { "id": 2, "type": "EffectPackEventType", "filename": "flash.epk" } ] },
    { "name": "GP_base", "view": { "of": "cast_2h_01" }, "events": [ { "id": 9, "type": "StandardEventType" } ] },
    { "name": "AU_base_R", "view": { "of": "cast_bow_01", "inherit_animation_events": [ "GP_base", "FX_base_R" ] } },
    { "name": "arc_unarmed_01", "view": { "of": "cast_unarmed_01", "inherit_animation_events": [ "AU_base_R" ] }, "client_events": [ { "id": 2, "type": "EffectPackEventType", "filename": "own.epk" } ] },
    { "name": "loop_a", "view": { "of": "x", "inherit_animation_events": [ "loop_b" ] } },
    { "name": "loop_b", "view": { "of": "x", "inherit_animation_events": [ "loop_a" ] } }
] }"#).unwrap();
        let mut loader = |_: &str| Some(format!("version 2\n{}", doc).into_bytes());
        let timeline = Timeline::read("t.atl", &mut loader).unwrap();
        let files = |clip: &str| timeline.events(clip).iter().filter_map(|e| e.get("filename").and_then(Value::as_str)).collect::<Vec<_>>();
        assert_eq!(files("arc_unarmed_01"), vec!["own.epk", "hand.epk"], "its own event puts by the inherited one of the same id");
        assert_eq!(files("AU_base_R"), vec!["hand.epk", "flash.epk"]);
        assert!(files("loop_a").is_empty());
    }
}
