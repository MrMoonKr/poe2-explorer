//! Projectiles: which a skill may fire, when and where its clips let it go, and its flight.
//!
//! No table ties a player's skill to its projectile: the server picks it. A `Projectiles` row whose id is
//! the skill's own name, as `Metadata/Projectiles/BallLightningPlayer` for active skill `ball_lightning_player`,
//! is offered as a guess. The clip lets it go at its `contact` event, a server event of the timeline kept
//! apart from the client events, at the place the event gives. From there it flies straight ahead, which is -Y.
//!
//! The flight is drawn by the viewer's own means: the timeline is served with events that put the projectile's
//! object on the body at the place it is let go, playing its flight animation and then its impact one, and
//! once the body is put together those effects are moved onto a bone that runs along the flight. The
//! projectile's own model, an arrow's shaft or a bolt's head, hangs from that bone too, seen only in flight.

use crate::parsers::model::pose::{turning, Showing, Skeleton};
use crate::ui::effects::Effects;
use crate::ui::mesh_preview::MeshData;
use crate::ui::links;
use crate::ui::object_viewer::Loader;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// How far a projectile is shown flying, at most, and for how long.
const MAX_DISTANCE: f32 = 1500.0;
const MAX_SECONDS: f32 = 1.0;
/// How long the clip runs on after the flight, for the impact to play.
const IMPACT_SECONDS: f32 = 0.6;
/// Where a clip with no `contact` event lets go, in seconds and in the body's space.
const GUESSED_TIME: f32 = 0.5;
const GUESSED_PLACE: [f32; 3] = [0.0, -60.0, -120.0];
/// The way the body faces.
const AHEAD: [f32; 3] = [0.0, -1.0, 0.0];
/// The way a projectile's model points in its own space.
const MODEL_AHEAD: [f32; 3] = [0.0, -1.0, 0.0];
/// How many timelines one timeline may extend through, and views one animation may be followed through.
const MAX_DEPTH: usize = 8;

/// A row of `Projectiles`.
#[derive(Debug, Clone, PartialEq)]
pub struct Projectile {
    pub id: String,
    pub object: String,
    pub flight: Option<String>,
    pub impact: Option<String>,
    /// Units a second.
    pub speed: f32,
}

impl Projectile {
    /// The distance and seconds of the flight shown.
    pub fn flight_shown(&self) -> (f32, f32) {
        let speed = self.speed.max(1.0);
        let seconds = MAX_SECONDS.min(MAX_DISTANCE / speed);
        (speed * seconds, seconds)
    }
}

fn plain(s: &str) -> String {
    s.rsplit('/').next().unwrap_or(s).chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase()
}

/// The projectiles named as the skill is, by any of `names`, with or without `player` after: those of the game's own art before cosmetic ones.
pub fn candidates<'p>(projectiles: &'p [Projectile], names: &[&str]) -> Vec<&'p Projectile> {
    let mut keys: Vec<String> = Vec::new();
    for name in names {
        let key = plain(name);
        if key.is_empty() {
            continue;
        }
        let bare = key.strip_suffix("player").map(str::to_string);
        for k in [Some(format!("{}player", key)), Some(key), bare].into_iter().flatten() {
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    let mut out: Vec<&Projectile> = projectiles.iter().filter(|p| keys.contains(&plain(&p.id))).collect();
    out.sort_by_key(|p| (p.object.to_ascii_lowercase().contains("/microtransactions/"), keys.iter().position(|k| *k == plain(&p.id)), p.id.len()));
    out
}

/// One animation of a timeline as far as server events go.
#[derive(Debug, Clone, Default)]
struct Animation {
    view_of: Option<String>,
    inherits: Vec<String>,
    events: Vec<Value>,
}

fn id_of(event: &Value) -> Option<u64> {
    event.get("id").and_then(Value::as_u64)
}

/// Lays event `new` over the events of the same id: its fields over theirs.
fn lay_event(events: &mut Vec<Value>, new: &Value) {
    match id_of(new).and_then(|id| events.iter_mut().find(|e| id_of(e) == Some(id))) {
        Some(old) => {
            if let (Some(old), Some(new)) = (old.as_object_mut(), new.as_object()) {
                for (k, v) in new {
                    old.insert(k.clone(), v.clone());
                }
            }
        }
        None => events.push(new.clone()),
    }
}

/// The timeline's animations with the server events of each, read with the timelines it extends, and the document of the file itself.
pub struct Timeline {
    animations: HashMap<String, Animation>,
    /// The file's own document and its `version` line.
    pub own: Option<(String, Value)>,
}

impl Timeline {
    pub fn read(path: &str, loader: &mut Loader<'_>) -> Self {
        let mut docs: Vec<(String, Value)> = Vec::new();
        let mut next = Some(links::normalize(path));
        while let Some(path) = next.take().filter(|_| docs.len() <= MAX_DEPTH) {
            let Some(text) = loader(&path).map(|b| crate::parsers::utils::decode_text_lossy(&b)) else { break };
            let Some(doc) = crate::ui::effects::timeline::Timeline::document(&text) else { break };
            next = doc.get("extends").and_then(Value::as_str).map(links::normalize);
            let version = text.lines().next().filter(|l| l.trim_start().starts_with("version")).unwrap_or("version 2").trim().to_string();
            docs.push((version, doc));
        }
        let mut animations: HashMap<String, Animation> = HashMap::new();
        for (_, doc) in docs.iter().rev() {
            for anim in doc.get("animations").and_then(Value::as_array).into_iter().flatten() {
                let Some(name) = anim.get("name").and_then(Value::as_str) else { continue };
                let entry = animations.entry(name.to_ascii_lowercase()).or_default();
                if let Some(of) = anim.pointer("/view/of").and_then(Value::as_str) {
                    entry.view_of = Some(of.to_string());
                }
                if let Some(list) = anim.pointer("/view/inherit_animation_events").and_then(Value::as_array) {
                    entry.inherits = list.iter().filter_map(Value::as_str).map(str::to_string).collect();
                }
                for event in anim.get("events").and_then(Value::as_array).into_iter().flatten() {
                    lay_event(&mut entry.events, event);
                }
            }
        }
        Self { animations, own: docs.into_iter().next() }
    }

    /// The server events clip `name` plays: those of the animation it views when it has none of its own, then those it inherits, with its own laid over them.
    fn events(&self, name: &str, depth: usize, seen: &mut Vec<String>) -> Vec<Value> {
        let key = name.to_ascii_lowercase();
        if depth > MAX_DEPTH || seen.contains(&key) {
            return Vec::new();
        }
        seen.push(key.clone());
        let Some(animation) = self.animations.get(&key) else { return Vec::new() };
        let mut out: Vec<Value> = Vec::new();
        let take = |events: Vec<Value>, out: &mut Vec<Value>| {
            for e in events {
                if id_of(&e).is_none() || !out.iter().any(|o| id_of(o) == id_of(&e)) {
                    out.push(e);
                }
            }
        };
        if animation.events.is_empty() {
            if let Some(of) = &animation.view_of {
                take(self.events(of, depth + 1, seen), &mut out);
            }
        }
        for other in &animation.inherits {
            take(self.events(other, depth + 1, seen), &mut out);
        }
        for own in &animation.events {
            lay_event(&mut out, own);
        }
        out
    }

    /// When and where clip `name` lets go: the time of its `contact` event and the place it gives, if it has one.
    pub fn release(&self, name: &str) -> Option<(f32, Option<[f32; 3]>)> {
        let events = self.events(name, 0, &mut Vec::new());
        let contact = events.iter().find(|e| e.get("name").and_then(Value::as_str) == Some("contact"))?;
        let time = contact.get("time").and_then(Value::as_f64)? as f32;
        let place = contact.get("position").and_then(Value::as_array).filter(|a| a.len() == 3).map(|a| std::array::from_fn(|i| a[i].as_f64().unwrap_or(0.0) as f32));
        Some((time, place))
    }

    /// The animation names of this timeline that `pattern` matches.
    pub fn names(&self, pattern: &str) -> Vec<String> {
        self.animations.keys().filter(|n| crate::ui::effects::matches(pattern, n)).cloned().collect()
    }

    fn inherits(&self, name: &str) -> Vec<String> {
        self.animations.get(&name.to_ascii_lowercase()).map(|a| a.inherits.clone()).unwrap_or_default()
    }
}

/// One clip's flight: when it lets go, from where, and to where it flies.
#[derive(Debug, Clone, PartialEq)]
pub struct Flight {
    pub clip: String,
    pub start: f32,
    pub seconds: f32,
    pub from: [f32; 3],
    pub to: [f32; 3],
    /// Whether the clip names no `contact`, so the time and place are guessed.
    pub guessed: bool,
}

impl Flight {
    pub fn of(timeline: &Timeline, clip: &str, projectile: &Projectile) -> Self {
        let (distance, seconds) = projectile.flight_shown();
        let release = timeline.release(clip);
        let start = release.map_or(GUESSED_TIME, |r| r.0);
        let from = release.and_then(|r| r.1).unwrap_or(GUESSED_PLACE);
        let to = std::array::from_fn(|i| from[i] + AHEAD[i] * distance);
        Self { clip: clip.to_string(), start, seconds, from, to, guessed: release.is_none() }
    }
}

/// The name of the animation the flights' events are put in.
fn holder_name(clip: &str) -> String {
    format!("player_effects_projectile_{}", clip.to_ascii_lowercase())
}

/// The file's own document with, for each flight, events that put the projectile on the body where the clip lets it go, flying and then hitting; the clip's animation takes them on from an animation added to hold them.
pub fn served_timeline(timeline: &Timeline, flights: &[Flight], projectile: &Projectile) -> Option<Vec<u8>> {
    let (version, mut doc) = timeline.own.clone()?;
    let animations = doc.as_object_mut()?.entry("animations").or_insert_with(|| Value::Array(Vec::new())).as_array_mut()?;
    for (n, flight) in flights.iter().enumerate() {
        let put = |id: u64, time: f32, end: f32, animation: &Option<String>| {
            let mut e = json!({ "id": id, "type": "AttachedAnimatedObjectEventType", "time": time, "end_time": end, "filename": projectile.object, "from": { "parent_bone": "<root>" }, "offset": { "translation": flight.from } });
            if let Some(a) = animation {
                e["animation"] = json!(a);
            }
            e
        };
        let land = flight.start + flight.seconds;
        let id = 4_100_000_000 + 2 * n as u64;
        let events = vec![put(id, flight.start, land, &projectile.flight), put(id + 1, land, land + IMPACT_SECONDS, &projectile.impact)];
        let holder = holder_name(&flight.clip);
        animations.push(json!({ "name": holder, "client_events": events }));
        let own = animations.iter_mut().find(|a| a.get("name").and_then(Value::as_str).is_some_and(|n| n.eq_ignore_ascii_case(&flight.clip)));
        match own {
            Some(anim) => {
                let view = anim.as_object_mut()?.entry("view").or_insert_with(|| Value::Object(Map::new()));
                let list = view.as_object_mut()?.entry("inherit_animation_events").or_insert_with(|| Value::Array(Vec::new()));
                list.as_array_mut()?.push(json!(holder));
            }
            // The clip's animation is a parent's: a line here keeps what it inherits there and adds the holder.
            None => {
                let mut inherits: Vec<Value> = timeline.inherits(&flight.clip).into_iter().map(Value::String).collect();
                inherits.push(json!(holder));
                animations.push(json!({ "name": flight.clip, "view": { "inherit_animation_events": inherits } }));
            }
        }
    }
    Some(format!("{}\n{}", version, doc).into_bytes())
}

/// A projectile's own model, with its skeleton and the clip it plays in flight.
pub struct Model {
    pub skeleton: Skeleton,
    pub mesh: MeshData,
    pub flight: Option<usize>,
}

impl Model {
    /// The model of the projectile's object, as the viewer puts it together; `None` when it has none, as a projectile all of light does not.
    pub fn load(projectile: &Projectile, loader: &mut Loader<'_>) -> Option<Self> {
        let object = crate::ui::animated_object_viewer::AnimatedObject::load_carrying(&links::normalize(&projectile.object), None, loader)?;
        let mesh = object.mesh.filter(|m| !m.positions.is_empty())?;
        let skeleton = object.skeleton.unwrap_or_default();
        if mesh.is_skinned() && mesh.highest_bone().is_some_and(|b| b as usize >= skeleton.len()) {
            return None;
        }
        let flight = projectile.flight.as_deref().and_then(|f| skeleton.clips.iter().position(|c| c.name.eq_ignore_ascii_case(f)));
        Some(Self { skeleton, mesh, flight })
    }
}

/// Moves the effects the flights' events put on the body onto a bone that runs each flight, hangs the projectile's model from it in flight, and lengthens each clip for its impact; returns how many effects moved.
pub fn fly(skeleton: &mut Skeleton, effects: Option<&mut Effects>, mesh: &mut Option<MeshData>, model: Option<Model>, flights: &[Flight]) -> usize {
    let mut legs = Vec::new();
    for flight in flights {
        let Some(clip) = skeleton.clips.iter().position(|c| c.name.eq_ignore_ascii_case(&flight.clip)) else { continue };
        let fps = skeleton.clips[clip].fps;
        legs.push((clip, flight.start * fps, (flight.start + flight.seconds) * fps, flight.from, flight.to));
    }
    if legs.is_empty() {
        return 0;
    }
    let bone = skeleton.add_mover("projectile", &legs);
    if let Some(model) = model {
        // A projectile's model points its tip along its own -Y, as arrows and bolts are made: it is turned to point where it flies.
        let shows: Vec<Showing> = legs.iter().map(|&(clip, start, end, from, to)| Showing { clip, start, end, plays: model.flight, turn: turning(MODEL_AHEAD, std::array::from_fn(|i| to[i] - from[i])) }).collect();
        let socket = skeleton.add_shown("projectile model", bone, &model.skeleton, &shows);
        let mut part = model.mesh;
        part.ride(socket + 1, socket);
        match mesh {
            Some(whole) => whole.append(part),
            None => *mesh = Some(part),
        }
    }
    for &(clip, _, end, _, _) in &legs {
        let fps = skeleton.clips[clip].fps;
        skeleton.clips[clip].frames = skeleton.clips[clip].frames.max(end + IMPACT_SECONDS * fps);
    }
    let Some(effects) = effects else { return 0 };
    let placed = |anchor: &crate::ui::effects::Anchor| matches!(anchor.bones.as_slice(), [(0, at)] if flights.iter().any(|f| f.from == *at));
    let mut moved = 0;
    for anchor in effects.emitters.iter_mut().map(|e| &mut e.anchor).chain(effects.trails.iter_mut().map(|t| &mut t.anchor)) {
        if placed(anchor) {
            anchor.bones = vec![(bone, [0.0; 3])];
            moved += 1;
        }
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projectile(id: &str, object: &str) -> Projectile {
        Projectile { id: id.to_string(), object: object.to_string(), flight: Some("projectile".into()), impact: Some("impact".into()), speed: 1000.0 }
    }

    #[test]
    fn a_projectile_named_as_the_skill_is_offered_and_art_of_the_game_comes_first() {
        let all = vec![
            projectile("Metadata/Projectiles/BallLightningPlayerMTX", "Metadata/Effects/Microtransactions/x.ao"),
            projectile("Metadata/Projectiles/BallLightning", "Metadata/Effects/Spells/b.ao"),
            projectile("Metadata/Projectiles/BallLightningPlayer", "Metadata/Effects/Spells/a.ao"),
            projectile("Metadata/Projectiles/ArcticBreath", "Metadata/Effects/Spells/c.ao"),
        ];
        let found: Vec<&str> = candidates(&all, &["ball_lightning_player", "BallLightning"]).into_iter().map(|p| p.id.as_str()).collect();
        assert_eq!(found, vec!["Metadata/Projectiles/BallLightningPlayer", "Metadata/Projectiles/BallLightning"]);
        assert!(candidates(&all, &["Arc"]).is_empty(), "a name the projectile's only starts with is no match");
    }

    const ATL: &str = r#"version 2
{ "animations": [
    { "name": "GP_base_01", "view": { "of": "x" }, "events": [ { "id": 7, "type": "StandardEventType", "time": 0.5, "name": "contact", "position": [0.0, -91.0, -146.0] } ] },
    { "name": "GP_base_02", "view": { "of": "y", "inherit_animation_events": [ "GP_base_01" ] }, "events": [ { "id": 7, "time": 0.4 } ] },
    { "name": "AU_base_02", "view": { "of": "z", "inherit_animation_events": [ "GP_base_02" ] } },
    { "name": "arc_unarmed_02", "view": { "of": "q", "inherit_animation_events": [ "AU_base_02" ] } },
    { "name": "walk_01", "events": [] }
] }"#;

    #[test]
    fn a_clip_lets_go_at_the_contact_it_inherits_at_the_time_its_own_line_moves_it_to() {
        let mut loader = |_: &str| Some(ATL.as_bytes().to_vec());
        let timeline = Timeline::read("t.atl", &mut loader);
        assert_eq!(timeline.release("arc_unarmed_02"), Some((0.4, Some([0.0, -91.0, -146.0]))));
        assert_eq!(timeline.release("GP_base_01").map(|r| r.0), Some(0.5));
        assert_eq!(timeline.release("walk_01"), None);
        let ball = projectile("Metadata/Projectiles/Ball", "Metadata/E/ball.ao");
        let flight = Flight::of(&timeline, "arc_unarmed_02", &ball);
        assert_eq!((flight.start, flight.seconds, flight.guessed), (0.4, 1.0, false));
        assert_eq!(flight.to, [0.0, -1091.0, -146.0]);
        assert!(Flight::of(&timeline, "walk_01", &ball).guessed);
    }

    #[test]
    fn the_served_timeline_puts_the_flight_and_impact_on_the_clip_it_keeps_the_rest_of() {
        let mut loader = |_: &str| Some(ATL.as_bytes().to_vec());
        let timeline = Timeline::read("t.atl", &mut loader);
        let ball = projectile("Metadata/Projectiles/Ball", "Metadata/E/ball.ao");
        let flights = vec![Flight::of(&timeline, "arc_unarmed_02", &ball), Flight::of(&timeline, "cast_from_parent_01", &ball)];
        let served = served_timeline(&timeline, &flights, &ball).unwrap();
        let mut serve = |_: &str| Some(served.clone());
        let read = crate::ui::effects::timeline::Timeline::read("t.atl", &mut serve).unwrap();
        let events = read.events("arc_unarmed_02");
        let files: Vec<(&str, Option<&str>)> = events.iter().map(|e| (e["filename"].as_str().unwrap_or(""), e.get("animation").and_then(Value::as_str))).collect();
        assert_eq!(files, vec![("Metadata/E/ball.ao", Some("projectile")), ("Metadata/E/ball.ao", Some("impact"))]);
        assert_eq!(events[0]["offset"]["translation"], json!([0.0, -91.0, -146.0]));
        assert_eq!(events[1]["time"].as_f64().map(|t| t as f32), Some(1.4));
        assert_eq!(read.events("cast_from_parent_01").len(), 2, "a clip the file does not name takes the events too");
        assert_eq!(Timeline::read("t.atl", &mut serve).release("arc_unarmed_02").map(|r| r.0), Some(0.4), "its server events are kept");
    }
}
