//! The classes a player can be and the skills they can use, read from the game's tables.

use crate::dat::relational::{FileSource, RelationalReader};
use crate::dat::schema::Schema;
use crate::projectile::Projectile;

/// A class from `Characters`.
#[derive(Debug, Clone, PartialEq)]
pub struct Class {
    pub id: String,
    pub name: String,
    pub object: String,
    pub actions: String,
    /// The `BaseItemTypes` the class starts holding, by id.
    pub start_weapons: Vec<String>,
}

/// A stance from `ItemStances`: the way of holding an item, which the action files' stances are named from.
#[derive(Debug, Clone, PartialEq)]
pub struct Stance {
    pub id: String,
    /// Whether the item is held in the off hand, as shields are.
    pub off_hand: bool,
}

/// An item that can be held, from `BaseItemTypes`, with the stance it is held in and its object as held.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub stance: String,
    pub object: String,
    pub drop_level: i64,
}

/// A skill from `GrantedEffects`, named by its active skill.
#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub active: String,
    /// The `Animation` the skill plays, by id: the action of that name in the player's action files.
    pub animation: Option<String>,
}

/// What the tables give, or why they gave nothing.
#[derive(Debug, Default)]
pub struct Catalog {
    pub classes: Vec<Class>,
    pub skills: Vec<Skill>,
    pub stances: Vec<Stance>,
    pub items: Vec<Item>,
    pub projectiles: Vec<Projectile>,
    pub problems: Vec<String>,
}

impl Catalog {
    pub fn read(source: &dyn FileSource, schema: &Schema, is_poe2: bool) -> Self {
        let tables = RelationalReader::new(source, schema, is_poe2);
        let mut out = Catalog::default();
        let mut table = |name: &str| match tables.table(name) {
            None => {
                out.problems.push(format!("{} could not be read", name));
                None
            }
            Some(t) if t.fit.is_broken() => {
                out.problems.push(format!("{} no longer fits the schema", name));
                None
            }
            Some(t) => Some(t),
        };
        let (characters, granted, active, animations) = (table("Characters"), table("GrantedEffects"), table("ActiveSkills"), table("Animation"));
        let (base_items, classes, stances, visuals) = (table("BaseItemTypes"), table("ItemClasses"), table("ItemStances"), table("ItemVisualIdentity"));
        let projectiles = table("Projectiles");
        let item_id = |k: usize| base_items.as_ref().and_then(|t| t.row(k)).map(|r| r.string("Id"));
        if let Some(characters) = characters {
            out.classes = characters
                .rows()
                .filter(|r| !r.str("AOFile").is_empty())
                .map(|r| Class {
                    id: r.string("Id"),
                    name: r.string("Name"),
                    object: r.string("AOFile"),
                    actions: r.string("ACTFile"),
                    start_weapons: r.list_keys("StartWeapons").into_iter().chain(r.key("StartingWeapon")).filter_map(item_id).collect(),
                })
                .collect();
        }
        if let (Some(base_items), Some(stances), Some(visuals)) = (&base_items, &stances, &visuals) {
            // The second column says the item goes in the off hand; the schema leaves it unnamed.
            out.stances = stances.rows().map(|r| Stance { id: r.string("Id"), off_hand: r.bool_at(1) }).collect();
            for row in base_items.rows() {
                let class = row.key("ItemClass").and_then(|k| classes.as_ref()?.row(k));
                let Some(stance) = row.key("ItemStance").or_else(|| class.and_then(|c| c.key("ItemStance"))).and_then(|k| stances.row(k)) else { continue };
                // The second file is the item as it is held; the first is how it lies on the ground.
                let Some(object) = row.key("ItemVisualIdentity").and_then(|k| visuals.row(k)).and_then(|v| [v.str("AOFile2"), v.str("AOFile")].into_iter().find(|f| !f.is_empty())) else { continue };
                out.items.push(Item { id: row.string("Id"), name: row.string("Name"), stance: stance.string("Id"), object: object.to_string(), drop_level: row.int("DropLevel") });
            }
        }
        if let (Some(granted), Some(active)) = (granted, active) {
            for row in granted.rows() {
                let Some(skill) = row.key("ActiveSkill").and_then(|k| active.row(k)) else { continue };
                let animation = row.key("Animation").and_then(|k| animations.as_ref()?.row(k)).map(|a| a.string("Id"));
                out.skills.push(Skill { id: row.string("Id"), name: skill.string("DisplayedName"), active: skill.string("Id"), animation });
            }
        }
        if let Some(projectiles) = projectiles {
            // A row may leave its object and animations to the row it inherits from.
            let rows: Vec<(String, Vec<String>, Vec<String>, Vec<String>, i64, String)> = projectiles
                .rows()
                .map(|r| (r.string("Id"), r.list_str("AOFiles"), r.list_str("LoopAnimationIds"), r.list_str("ImpactAnimationIds"), r.int("ProjectileSpeed"), r.string("InheritsFrom")))
                .collect();
            let find = |id: &str| rows.iter().find(|r| r.0.eq_ignore_ascii_case(id));
            for row in &rows {
                let mut chain = vec![row];
                while let Some(parent) = chain.last().filter(|r| !r.5.is_empty() && chain.len() < 8).and_then(|r| find(&r.5)) {
                    chain.push(parent);
                }
                let first = |pick: fn(&(String, Vec<String>, Vec<String>, Vec<String>, i64, String)) -> &Vec<String>| chain.iter().find_map(|r| pick(r).iter().find(|s| !s.is_empty()).cloned());
                let Some(object) = first(|r| &r.1) else { continue };
                let speed = chain.iter().map(|r| r.4).find(|s| *s > 0).unwrap_or(1000) as f32;
                out.projectiles.push(Projectile { id: row.0.clone(), object, flight: first(|r| &r.2), impact: first(|r| &r.3), speed });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test --release --bin player-effects scenes_real_data -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn scenes_real_data() {
        use crate::ui::effects::When;
        let (reader, steam, index) = crate::parsers::real_install();
        let fetch = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let mut loader = |p: &str| fetch(p);
        let schema: Schema = serde_json::from_str(&std::fs::read_to_string(crate::settings::AppSettings::get_app_data_dir().join("schema.min.json")).unwrap()).unwrap();
        let catalog = Catalog::read(&fetch, &schema, true);
        assert!(catalog.problems.is_empty(), "{:?}", catalog.problems);
        assert_eq!(catalog.classes.len(), 12);
        let class = catalog.classes.iter().find(|c| c.name == "Sorceress").unwrap();
        let actions = crate::actions::Actions::read(&class.actions, &mut loader);
        let mut anims: Vec<&str> = catalog.skills.iter().filter_map(|s| s.animation.as_deref()).filter(|a| actions.has(a)).collect();
        anims.sort();
        anims.dedup();
        println!("{} animations the class has", anims.len());
        let picked: Vec<&str> = ["Arc", "ChargeStaff", "Fulgurate", "Blight", "Sunder", "PowerShotFire", "Fireball", "Spark", "BallLightning", "FrostBolt"].into_iter().filter(|a| anims.contains(a)).chain(anims.iter().copied().step_by(12)).collect();
        let (mut played, mut timed, mut drawn) = (0, 0, 0);
        let started = std::time::Instant::now();
        for anim in &picked {
            let timer = std::time::Instant::now();
            // The object's own stance, else the first that plays, as the app starts on.
            let steps = actions.resolve(anim);
            // A stance that holds something, to see the item held; else the object's own.
            let holds = |a: &&crate::actions::Action| a.timeline.is_some() && !crate::weapons::hands(&a.stance, &catalog.stances).is_empty();
            let first = steps.iter().find(holds).or_else(|| steps.iter().find(|a| a.timeline.is_some())).map(|a| a.stance.clone());
            let steps: Vec<_> = steps.into_iter().filter(|a| Some(&a.stance) == first.as_ref()).collect();
            let stance = steps.first().map(|a| a.stance.clone()).unwrap_or_default();
            let held: Vec<_> = crate::weapons::hands(&stance, &catalog.stances)
                .into_iter()
                .filter_map(|h| crate::weapons::pick(&catalog.items, &h.stance, class).map(|i| (h.role, h.socket.to_string(), i.object.clone())))
                .collect();
            let skills: Vec<&Skill> = catalog.skills.iter().filter(|s| s.animation.as_deref() == Some(*anim)).collect();
            let names: Vec<&str> = skills.iter().flat_map(|s| [s.id.as_str(), s.active.as_str(), s.name.as_str()]).chain([*anim]).collect();
            let fired = crate::projectile::candidates(&catalog.projectiles, &names).first().copied();
            let scene = crate::scene::Scene::load(class, anim, steps, held, fired, &mut loader);
            if let Some(fired) = fired {
                let moved = scene.object.as_ref().and_then(|o| o.effects.as_ref()).map_or(0, |e| e.emitters.iter().map(|e| &e.anchor).chain(e.trails.iter().map(|t| &t.anchor)).filter(|a| a.bones.iter().any(|b| scene.object.as_ref().and_then(|o| o.skeleton.as_ref()).is_some_and(|s| s.names[b.0] == "projectile"))).count());
                println!("     fires {} ({}), {} flights {:?}, {} effects fly, model {}", fired.id, fired.object, scene.flights.len(), scene.flights.iter().take(2).map(|f| (&f.clip, f.start, f.guessed)).collect::<Vec<_>>(), moved, scene.object.as_ref().and_then(|o| o.skeleton.as_ref()).is_some_and(|s| s.names.iter().any(|n| n == "projectile model")));
            }
            for s in scene.object.iter().flat_map(|o| o.sources.iter()).filter(|s| matches!(s.role, "main hand" | "off hand")) {
                println!("     {} {} {:?}", s.role, s.path, s.problem);
            }
            let spawned = scene.object.as_ref().and_then(|o| o.effects.as_ref()).map_or(0, |e| e.notes.iter().filter(|n| n.on == "<root>" && n.drawn > 0).count());
            println!("     {} effect files drawn at the root, as objects left in the world are", spawned);
            let notes: Vec<_> = scene.object.as_ref().and_then(|o| o.effects.as_ref()).map(|e| e.notes.iter().filter(|n| matches!(n.when, When::During { .. })).collect()).unwrap_or_default();
            played += !scene.played.is_empty() as usize;
            timed += notes.len();
            drawn += notes.iter().filter(|n| n.drawn > 0).count();
            let clips: Vec<&str> = scene.object.as_ref().and_then(|o| o.skeleton.as_ref()).map(|s| scene.played.iter().map(|p| s.clips[p.clip].name.as_str()).collect()).unwrap_or_default();
            println!("{anim}: {} steps, {} clips {:?}, {} timed effects ({} drawn), {:?}, {:.2} s", scene.actions.len(), clips.len(), &clips[..clips.len().min(3)], notes.len(), notes.iter().filter(|n| n.drawn > 0).count(), scene.problem, timer.elapsed().as_secs_f64());
            for n in notes.iter().filter(|n| n.drawn == 0).take(3) {
                println!("     undrawn {} on {} {:?}", n.path, n.on, n.problem);
            }
            for a in scene.actions.iter().filter(|a| a.problem.is_some()).take(2) {
                println!("     {} {:?} {:?} {:?}", a.stance_label(), a.clips, a.timeline, a.problem);
            }
        }
        println!("{} of {} actions play a clip; {} of {} timed effect files drawn; {:.1} s", played, picked.len(), drawn, timed, started.elapsed().as_secs_f64());
        assert!(played * 2 >= picked.len(), "only {} of {} actions play", played, picked.len());
    }

    /// `cargo test --release --bin player-effects a_projectile_model_flies_real_data -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn a_projectile_model_flies_real_data() {
        let (reader, steam, index) = crate::parsers::real_install();
        let fetch = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let mut loader = |p: &str| fetch(p);
        let schema: Schema = serde_json::from_str(&std::fs::read_to_string(crate::settings::AppSettings::get_app_data_dir().join("schema.min.json")).unwrap()).unwrap();
        let catalog = Catalog::read(&fetch, &schema, true);
        let class = catalog.classes.iter().find(|c| c.name == "Sorceress").unwrap();
        let actions = crate::actions::Actions::read(&class.actions, &mut loader);
        let steps: Vec<_> = actions.resolve("GreaterFrostbolt").into_iter().filter(|a| a.stance.is_empty() && a.timeline.is_some()).collect();
        let fired = catalog.projectiles.iter().find(|p| p.id == "Metadata/Projectiles/FrostBolt").unwrap();
        let scene = crate::scene::Scene::load(class, "GreaterFrostbolt", steps, Vec::new(), Some(fired), &mut loader);
        let object = scene.object.as_ref().unwrap();
        let (skeleton, mesh) = (object.skeleton.as_ref().unwrap(), object.mesh.as_ref().unwrap());
        let socket = skeleton.names.iter().position(|n| n == "projectile model").expect("the model is hung");
        let flight = &scene.flights[0];
        let clip = skeleton.clips.iter().position(|c| c.name.eq_ignore_ascii_case(&flight.clip)).unwrap();
        let fps = skeleton.clips[clip].fps;
        // The model's vertices, where the pose at `seconds` puts them.
        let place = |seconds: f32| {
            let posed = mesh.posed(&skeleton.skinning(&skeleton.pose(Some(clip), seconds * fps)));
            let own: Vec<[f32; 3]> = posed.positions.iter().zip(&mesh.skin).filter(|(_, (b, w))| b.iter().zip(w).any(|(b, w)| *w > 0 && *b as usize > socket)).map(|(p, _)| *p).collect();
            let low: [f32; 3] = std::array::from_fn(|k| own.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min));
            let high: [f32; 3] = std::array::from_fn(|k| own.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max));
            (own.len(), low, high)
        };
        for t in [0.1, flight.start + 0.1, flight.start + flight.seconds * 0.5, flight.start + flight.seconds + 0.3] {
            let (n, low, high) = place(t);
            println!("{:.2} s: {} vertices from {:?} to {:?}", t, n, low, high);
        }
        let (_, low, high) = place(flight.start + flight.seconds * 0.5);
        let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, (low[2] + high[2]) / 2.0];
        let expected = [(flight.from[0] + flight.to[0]) / 2.0, (flight.from[1] + flight.to[1]) / 2.0, (flight.from[2] + flight.to[2]) / 2.0];
        println!("middle of flight: model at {:?}, the flight at {:?}", middle, expected);
        assert!((0..3).all(|k| (middle[k] - expected[k]).abs() < 80.0));
        let (_, low, high) = place(0.1);
        assert!((0..3).all(|k| high[k] - low[k] < 1.0), "out of sight before it is let go");
    }

    /// Arrows, bolts and spears point their tip along their own -Y, which the app turns to where they fly.
    /// `cargo test --release --bin player-effects projectile_models_point_along_minus_y_real_data -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn projectile_models_point_along_minus_y_real_data() {
        let (reader, steam, index) = crate::parsers::real_install();
        let fetch = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let mut loader = |p: &str| fetch(p);
        let schema: Schema = serde_json::from_str(&std::fs::read_to_string(crate::settings::AppSettings::get_app_data_dir().join("schema.min.json")).unwrap()).unwrap();
        let catalog = Catalog::read(&fetch, &schema, true);
        for id in ["BurningArrow", "CausticArrow", "SplitArrowDefault", "FrenzyArrow", "IceArrow", "LargeArrow", "TetheringArrow", "StatueSpearGold"] {
            let p = catalog.projectiles.iter().find(|p| p.id.ends_with(&format!("/{}", id))).unwrap();
            let m = crate::projectile::Model::load(p, &mut loader).unwrap();
            let ys = || m.mesh.positions.iter().map(|p| p[1]);
            let (low, high) = (ys().fold(f32::INFINITY, f32::min), ys().fold(f32::NEG_INFINITY, f32::max));
            // How far across the model is within a few units of one end: a tip comes to a point, fletching does not.
            let across = |end: f32| m.mesh.positions.iter().filter(|p| (p[1] - end).abs() < 4.0).map(|p| p[0].abs().max(p[2].abs())).fold(0.0f32, f32::max);
            println!("{id}: along Y {:.0}..{:.0}, {:.1} across at -Y, {:.1} at +Y", low, high, across(low), across(high));
            // The model is placed by its head, so the shaft runs out behind, along +Y; an arrow's head also comes to a point, where a spear's is a blade.
            assert!(low.abs() < high.abs(), "{id} trails along -Y");
            assert!(id.contains("Spear") || across(low) < across(high), "{id} comes to a point along +Y");
        }
    }

    #[test]
    #[ignore]
    fn dump_effect_files_probe() {
        let (reader, steam, index) = crate::parsers::real_install();
        let fetch = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let out = &std::env::temp_dir().join("fx");
        std::fs::create_dir_all(out).unwrap();
        let mut queue: Vec<String> = std::env::var("FX").unwrap().split(';').map(str::to_string).collect();
        let mut seen = Vec::new();
        while let Some(path) = queue.pop() {
            let path = crate::ui::links::normalize(&path);
            if seen.contains(&path) || seen.len() > 60 { continue }
            seen.push(path.clone());
            let Some(bytes) = fetch(&path) else { println!("missing {path}"); continue };
            let text = crate::parsers::utils::decode_text_lossy(&bytes);
            std::fs::write(out.join(path.replace('/', "__")), &text).unwrap();
            println!("{} ({} bytes)", path, bytes.len());
            let lower = path.to_ascii_lowercase();
            if lower.ends_with(".ao") || lower.ends_with(".aoc") || lower.ends_with(".pet") || lower.ends_with(".epk") || lower.ends_with(".mat") {
                for piece in text.split('"') {
                    let l = piece.to_ascii_lowercase();
                    if [".pet", ".epk", ".aoc", ".mat", ".fxgraph", ".trl", ".ao"].iter().any(|e| l.ends_with(e)) && l.contains('/') && !l.contains(' ') {
                        queue.push(piece.to_string());
                    }
                }
            }
        }
    }

    #[test]
    #[ignore]
    fn mesh_bounds_probe() {
        let (reader, steam, index) = crate::parsers::real_install();
        let path = std::env::var("MESH").unwrap();
        let bytes = crate::bundles::extract::find_file_info_by_path(&index, &path).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref())).unwrap();
        let model = crate::parsers::model::parse_model(&path, &bytes).unwrap();
        let mesh = crate::ui::mesh_preview::extract(&model).unwrap();
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in &mesh.positions {
            for k in 0..3 { lo[k] = lo[k].min(p[k]); hi[k] = hi[k].max(p[k]); }
        }
        println!("{} corners, from {lo:?} to {hi:?}", mesh.positions.len());
        for (p, uv) in mesh.positions.iter().zip(&mesh.uvs).step_by(mesh.positions.len() / 12 + 1) { println!("{p:?} {uv:?}"); }
    }

    #[test]
    #[ignore]
    fn shader_paths_probe() {
        let (_reader, _steam, index) = crate::parsers::real_install();
        let mut exts: std::collections::BTreeMap<String, usize> = Default::default();
        let mut hits = Vec::new();
        for f in index.files.values() {
            let l = f.path.to_ascii_lowercase();
            let want = std::env::var("FXQ").unwrap_or_else(|_| "shaders/".into());
            if want.split(';').all(|w| l.contains(w)) {
                *exts.entry(l.rsplit('.').next().unwrap_or("").to_string()).or_default() += 1;
                hits.push(f.path.clone());
            }
        }
        println!("{:?}", exts);
        hits.sort();
        for h in hits.iter().take(3000) { println!("{h}"); }
        println!("{} hits", hits.len());
    }
}
