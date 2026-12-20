//! The classes a player can be and the skills they can use, read from the game's tables.

use crate::dat::relational::{FileSource, RelationalReader};
use crate::dat::schema::Schema;

/// A class from `Characters`.
#[derive(Debug, Clone, PartialEq)]
pub struct Class {
    pub id: String,
    pub name: String,
    pub object: String,
    pub actions: String,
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
        if let Some(characters) = characters {
            out.classes = characters
                .rows()
                .filter(|r| !r.str("AOFile").is_empty())
                .map(|r| Class { id: r.string("Id"), name: r.string("Name"), object: r.string("AOFile"), actions: r.string("ACTFile") })
                .collect();
        }
        if let (Some(granted), Some(active)) = (granted, active) {
            for row in granted.rows() {
                let Some(skill) = row.key("ActiveSkill").and_then(|k| active.row(k)) else { continue };
                let animation = row.key("Animation").and_then(|k| animations.as_ref()?.row(k)).map(|a| a.string("Id"));
                out.skills.push(Skill { id: row.string("Id"), name: skill.string("DisplayedName"), active: skill.string("Id"), animation });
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
        let picked: Vec<&str> = ["Arc", "Fireball", "Fulgurate"].into_iter().filter(|a| anims.contains(a)).chain(anims.iter().copied().step_by(12)).collect();
        let (mut played, mut timed, mut drawn) = (0, 0, 0);
        let started = std::time::Instant::now();
        for anim in &picked {
            let timer = std::time::Instant::now();
            // The object's own stance, else the first that plays, as the app starts on.
            let steps = actions.resolve(anim);
            let first = steps.iter().find(|a| a.timeline.is_some() && a.stance.is_empty()).or_else(|| steps.iter().find(|a| a.timeline.is_some())).map(|a| a.stance.clone());
            let steps: Vec<_> = steps.into_iter().filter(|a| Some(&a.stance) == first.as_ref()).collect();
            let scene = crate::scene::Scene::load(class, anim, steps, &mut loader);
            let notes: Vec<_> = scene.object.as_ref().and_then(|o| o.effects.as_ref()).map(|e| e.notes.iter().filter(|n| matches!(n.when, When::During { .. })).collect()).unwrap_or_default();
            played += !scene.played.is_empty() as usize;
            timed += notes.len();
            drawn += notes.iter().filter(|n| n.drawn > 0).count();
            let clips: Vec<&str> = scene.object.as_ref().and_then(|o| o.skeleton.as_ref()).map(|s| scene.played.iter().map(|p| s.clips[p.clip].name.as_str()).collect()).unwrap_or_default();
            println!("{anim}: {} steps, {} clips {:?}, {} timed effects ({} drawn), {:?}, {:.2} s", scene.actions.len(), clips.len(), &clips[..clips.len().min(3)], notes.len(), notes.iter().filter(|n| n.drawn > 0).count(), scene.problem, timer.elapsed().as_secs_f64());
            for a in scene.actions.iter().filter(|a| a.problem.is_some()).take(2) {
                println!("     {} {:?} {:?} {:?}", a.stance_label(), a.clips, a.timeline, a.problem);
            }
        }
        println!("{} of {} actions play a clip; {} of {} timed effect files drawn; {:.1} s", played, picked.len(), drawn, timed, started.elapsed().as_secs_f64());
        assert!(played * 2 >= picked.len(), "only {} of {} actions play", played, picked.len());
    }
}
