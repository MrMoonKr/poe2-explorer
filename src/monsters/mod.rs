//! Monster varieties as the tables describe them: who each one is, what it is
//! drawn with, what it carries and its base numbers, read once into plain data
//! a viewer can keep and hand between threads.

use crate::dat::relational::{FileSource, LoadedTable, RelationalReader, Row};
use crate::dat::schema::Schema;

mod details;
pub use details::{ModLine, Skill, Spawn, Text};

/// An item a monster holds: where it hangs, the bone or socket, and its object file.
pub type Item = (&'static str, String, String);

/// The item slots of `MonsterVarieties`: role, the column under either game's name, the socket it hangs from, and whether the column is a list.
const SLOTS: [(&str, [&str; 2], &str, bool); 4] = [
    ("main hand", ["Weapon1_ItemVisualIdentity", "Weapon1_ItemVisualIdentityKeys"], "R_Weapon", true),
    ("off hand", ["Weapon2_ItemVisualIdentity", "Weapon2_ItemVisualIdentityKeys"], "L_Weapon", true),
    ("back", ["Back_ItemVisualIdentity", "Back_ItemVisualIdentityKey"], "Back", false),
    ("helmet", ["Helmet_ItemVisualIdentity", "Helmet_ItemVisualIdentityKey"], "Head_Attachment", false),
];

/// Reads what a variety holds, through `ItemVisualIdentity`.
pub struct ItemReader<'t> {
    visuals: &'t LoadedTable,
    columns: Vec<(&'static str, &'static str, &'static str, bool)>,
}

impl<'t> ItemReader<'t> {
    pub fn new(varieties: &LoadedTable, visuals: &'t LoadedTable) -> Self {
        let columns = SLOTS.iter().filter_map(|(role, names, socket, list)| varieties.pick(names).map(|c| (*role, c, *socket, *list))).collect();
        Self { visuals, columns }
    }

    /// Each item the variety holds, as `(role, socket, file)`.
    pub fn items(&self, row: Row<'_>) -> Vec<Item> {
        // The second file is the item as it is held; the first is how it lies on the ground.
        let file = |k: usize| self.visuals.row(k).and_then(|r| [r.str("AOFile2"), r.str("AOFile")].into_iter().find(|f| !f.is_empty()).map(str::to_string));
        self.columns
            .iter()
            .filter_map(|(role, column, socket, list)| {
                let key = if *list { row.list_keys(column).first().copied() } else { row.key(column) };
                key.and_then(file).map(|f| (*role, socket.to_string(), f))
            })
            .collect()
    }
}

/// One element's resistance by tier, from `MonsterResistances`: PoE 2 lists each tier, PoE 1 names three difficulties.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Resistances {
    pub fire: Vec<i64>,
    pub cold: Vec<i64>,
    pub lightning: Vec<i64>,
    pub chaos: Vec<i64>,
}

/// One row of `MonsterVarieties`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Variety {
    pub row: usize,
    pub id: String,
    pub name: String,
    pub category: String,
    pub boss: bool,
    /// The `.ao` files it is drawn with; the first is the model.
    pub objects: Vec<String>,
    /// Action files, which name the timelines its clips play.
    pub acts: Vec<String>,
    /// Its `.ot`, without the extension, as the table gives it.
    pub object_type: String,
    pub ai: String,
    pub items: Vec<Item>,
    pub tags: Vec<String>,
    /// `MonsterTypes` row and the defences it gives, in hundredths as the table keeps them.
    pub monster_type: String,
    pub armour: i64,
    pub evasion: i64,
    pub energy_shield: i64,
    pub resistances: Resistances,
    /// Percentages of the base for its level.
    pub life: i64,
    pub damage: i64,
    pub experience: i64,
    /// Milliseconds between attacks.
    pub attack_time: i64,
    pub attack_crit: Option<f32>,
    pub movement_speed: i64,
    pub object_size: i64,
    pub model_size: i64,
    pub attack_distance: (i64, i64),
    pub aggro_range: (i64, i64),
    /// Filled in by [`Catalog::read_details`].
    pub mods: Vec<ModLine>,
    pub skills: Vec<Skill>,
    pub spawns: Vec<Spawn>,
}

impl Variety {
    /// Ids the client keeps for tests, cosmetics and tools rather than monsters a player meets.
    pub fn is_placeholder(&self) -> bool {
        const MARKERS: [&str; 7] = ["Test", "TEMP", "Mtx", "Royale", "DNT", "Daemon", "Invisible"];
        // Bracketed names like `[ANY MONSTER]` are the toolset's stand-ins.
        self.name.trim().is_empty() || self.name.starts_with('[') || MARKERS.iter().any(|m| self.id.contains(m) || self.name.contains(m))
    }

    /// What the list shows: the name, or the id where it has none.
    pub fn label(&self) -> &str {
        if self.name.trim().is_empty() { &self.id } else { &self.name }
    }
}

/// Every variety, in table order.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub varieties: Vec<Variety>,
    /// Whether the mods, skills and spawns have been read.
    pub details_read: bool,
    /// Why they could not be, when they could not.
    pub details_problem: Option<String>,
    /// The place whose `.env` the most varieties are found under, to light those found nowhere.
    pub common_light: Option<Spawn>,
}

impl Catalog {
    pub fn read(source: &dyn FileSource, schema: &Schema, is_poe2: bool) -> Result<Self, String> {
        let tables = RelationalReader::new(source, schema, is_poe2);
        let varieties = tables.table("MonsterVarieties").ok_or("MonsterVarieties is not in this install or the schema")?;
        if varieties.fit.is_broken() {
            return Err(format!("MonsterVarieties does not fit the schema: {}", varieties.fit.summary()));
        }
        let visuals = tables.table("ItemVisualIdentity").filter(|t| !t.fit.is_broken());
        let items = visuals.as_deref().map(|v| ItemReader::new(&varieties, v));
        let v = &varieties;
        let kind = v.pick(&["MonsterType", "MonsterTypesKey"]);
        let tags = v.pick(&["Tags", "TagsKeys"]);
        let object_type = v.pick(&["BaseMonsterTypeIndex", "ObjectType"]);
        let list = varieties
            .rows()
            .filter(|row| !row.id().is_empty())
            .map(|row| {
                let mut entry = Variety {
                    row: row.index,
                    id: row.id().to_string(),
                    name: row.string("Name"),
                    category: tables.deref(row, "MonsterCategory").map(|c| c.row().string("Name")).unwrap_or_default(),
                    boss: row.bool("BossHealthBar"),
                    objects: row.list_str("AOFiles"),
                    acts: row.list_str("ACTFiles"),
                    object_type: object_type.map(|c| row.string(c)).unwrap_or_default(),
                    ai: row.string("AISFile"),
                    items: items.as_ref().map(|i| i.items(row)).unwrap_or_default(),
                    tags: tags.map(|c| tables.deref_list_ids(row, c)).unwrap_or_default(),
                    life: row.int("LifeMultiplier"),
                    damage: row.int("DamageMultiplier"),
                    experience: row.int("ExperienceMultiplier"),
                    attack_time: row.int("AttackSpeed"),
                    attack_crit: row.get("AttackCrit").map(|_| row.float("AttackCrit")),
                    movement_speed: row.int("MovementSpeed"),
                    object_size: row.int("ObjectSize"),
                    model_size: row.int("ModelSizeMultiplier"),
                    attack_distance: (row.int("MinimumAttackDistance"), row.int("MaximumAttackDistance")),
                    aggro_range: (row.int("MinAgroRange"), row.int("MaxAgroRange")),
                    ..Default::default()
                };
                if let Some(t) = kind.and_then(|c| tables.deref(row, c)) {
                    let t = t.row();
                    entry.monster_type = t.id().to_string();
                    entry.armour = t.int("Armour");
                    entry.evasion = t.int("Evasion");
                    entry.energy_shield = t.int(if is_poe2 { "EnergyShieldFromLife" } else { "EnergyShield" });
                    entry.resistances = resistances(&tables, t, is_poe2);
                }
                entry
            })
            .collect();
        Ok(Self { varieties: list, details_read: false, details_problem: None, common_light: None })
    }
}

/// PoE 2 keeps a list per tier (`Fire1`..`Fire5`) and reads the first entry of each; PoE 1 a column per difficulty.
fn resistances(tables: &RelationalReader<'_>, kind: Row<'_>, is_poe2: bool) -> Resistances {
    let column = ["MonsterResistances", "Resistances"].into_iter().find(|c| kind.table.has_col(c));
    let Some(column) = column else { return Resistances::default() };
    let target = if is_poe2 { tables.deref_list(kind, column).into_iter().next() } else { tables.deref(kind, column) };
    let Some(target) = target else { return Resistances::default() };
    let r = target.row();
    let tiers = |element: &str| -> Vec<i64> {
        if is_poe2 {
            (1..=5).filter_map(|tier| r.list_int(&format!("{}{}", element, tier)).first().copied()).collect()
        } else {
            ["Normal", "Cruel", "Merciless"].iter().map(|d| r.int(&format!("{}{}", element, d))).collect()
        }
    };
    Resistances { fire: tiers("Fire"), cold: tiers("Cold"), lightning: tiers("Lightning"), chaos: tiers("Chaos") }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One found nowhere is lit as in the area whose `.env` the most varieties are found under.
    #[test]
    fn a_variety_found_nowhere_is_lit_as_most_are() {
        let spawn = |area: &str, environment: &str| Spawn { area: area.into(), environment: environment.into(), ..Default::default() };
        let mut c = Catalog::default();
        for spawns in [vec![spawn("Woods", "woods.env")], vec![spawn("Woods (Map)", "woods.env"), spawn("Woods", "woods.env")], vec![spawn("Cave", "cave.env")], Vec::new()] {
            c.varieties.push(Variety { spawns, ..Default::default() });
        }
        c.common_light = details::most_common_light(&c.varieties, |_| true);
        assert_eq!(c.common_light.as_ref().map(|s| s.environment.as_str()), Some("woods.env"));
        // An area without a sun is passed over for the next most common.
        assert_eq!(details::most_common_light(&c.varieties, |env| env != "woods.env").map(|s| s.environment), Some("cave.env".to_string()));
        assert_eq!(c.light_for(&c.varieties[2]).map(|(s, own)| (s.area.as_str(), own)), Some(("Cave", true)));
        assert_eq!(c.light_for(&c.varieties[3]).map(|(s, own)| (s.environment.as_str(), own)), Some(("woods.env", false)));
    }

    /// The model is lit by the first place it turns up whose area names a `.env`, the spawns being held lowest level first.
    #[test]
    fn the_first_spawn_with_an_environment_lights_the_model() {
        let spawn = |area: &str, environment: &str| Spawn { area: area.into(), environment: environment.into(), ..Default::default() };
        let mut v = Variety::default();
        assert!(v.first_lit_spawn().is_none());
        v.spawns = vec![spawn("Town", ""), spawn("Woods", "Metadata/EnvironmentSettings/woods.env"), spawn("Cave", "Metadata/EnvironmentSettings/cave.env")];
        assert_eq!(v.first_lit_spawn().map(|s| s.area.as_str()), Some("Woods"));
    }

    #[test]
    fn placeholders_are_unnamed_or_marked() {
        let named = |id: &str, name: &str| Variety { id: id.into(), name: name.into(), ..Default::default() };
        assert!(named("Metadata/Monsters/Foo", "").is_placeholder());
        assert!(named("Metadata/Monsters/TestSpawn", "Zombie").is_placeholder());
        assert!(named("Metadata/Monsters/Foo", "Zombie DNT").is_placeholder());
        assert!(named("Metadata/Monsters/Any", "[ANY MONSTER]").is_placeholder());
        assert!(!named("Metadata/Monsters/Zombies/Zombie", "Drowned").is_placeholder());
    }

    /// Assembles a spread of varieties' models and plays each skill's action on them, to see how many find a clip.
    /// Run with: cargo test --release monster_skills_play_real_data -- --ignored --nocapture
    #[test]
    #[ignore]
    fn monster_skills_play_real_data() {
        let (reader, steam, index) = crate::parsers::real_install();
        let fetch = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let schema: Schema = serde_json::from_str(&std::fs::read_to_string(crate::settings::AppSettings::get_app_data_dir().join("schema.min.json")).unwrap()).unwrap();
        let is_poe2 = crate::settings::AppSettings::load().game.is_poe2();
        let mut catalog = Catalog::read(&fetch, &schema, is_poe2).unwrap();
        catalog.read_details(&fetch, &schema, is_poe2).unwrap();
        let picked: Vec<&Variety> = catalog.varieties.iter().filter(|v| !v.is_placeholder() && !v.objects.is_empty() && v.skills.iter().any(|s| !s.animations.is_empty())).collect();
        let (mut skills, mut played, mut models) = (0, 0, 0);
        let mut missed: Vec<String> = Vec::new();
        for v in picked.iter().step_by((picked.len() / 40).max(1)) {
            let carried = crate::ui::animated_object_viewer::Carried { variety: Some(v.id.clone()), items: v.items.clone(), acts: v.acts.clone() };
            let mut loader = |p: &str| fetch(p);
            let Some(model) = crate::ui::animated_object_viewer::AnimatedObject::load_carrying(&v.objects[0], Some(&carried), &mut loader) else { continue };
            models += 1;
            for skill in v.skills.iter().filter(|s| !s.animations.is_empty()) {
                skills += 1;
                let mut anim = crate::ui::animated_object_viewer::AnimationState::default();
                match anim.play_action(&model, &skill.animations) {
                    Some(_) => played += 1,
                    None => missed.push(format!("{} {} {:?}", v.label(), skill.id, skill.animations)),
                }
            }
        }
        println!("{} models · {} of {} skills play a clip", models, played, skills);
        for m in missed.iter().take(15) {
            println!("  no clip: {}", m);
        }
        assert!(played * 2 > skills, "most skills should find their clip");
    }

    /// Reads the open install's catalog and prints what it found.
    /// Run with: cargo test --release monsters_real_data -- --ignored --nocapture
    #[test]
    #[ignore]
    fn monsters_real_data() {
        let (reader, steam, index) = crate::parsers::real_install();
        let fetch = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let schema: Schema = serde_json::from_str(&std::fs::read_to_string(crate::settings::AppSettings::get_app_data_dir().join("schema.min.json")).expect("schema.min.json (run the app once first)")).unwrap();
        let catalog = Catalog::read(&fetch, &schema, crate::settings::AppSettings::load().game.is_poe2()).unwrap();
        let real: Vec<&Variety> = catalog.varieties.iter().filter(|v| !v.is_placeholder()).collect();
        let count = |f: &dyn Fn(&Variety) -> bool| real.iter().filter(|v| f(v)).count();
        println!(
            "{} varieties, {} named · drawn {} · carrying {} · bosses {} · with a category {} · with resistances {}",
            catalog.varieties.len(),
            real.len(),
            count(&|v| !v.objects.is_empty()),
            count(&|v| !v.items.is_empty()),
            count(&|v| v.boss),
            count(&|v| !v.category.is_empty()),
            count(&|v| !v.resistances.fire.is_empty()),
        );
        for v in real.iter().step_by((real.len() / 8).max(1)) {
            println!("{:<40} {:<12} life {:>4}% dmg {:>4}% res {:?} {:?}", v.label(), v.category, v.life, v.damage, v.resistances.fire, v.objects.first());
        }
        let mut catalog = catalog;
        let started = std::time::Instant::now();
        catalog.read_details(&fetch, &schema, crate::settings::AppSettings::load().game.is_poe2()).unwrap();
        let real: Vec<&Variety> = catalog.varieties.iter().filter(|v| !v.is_placeholder()).collect();
        let count = |f: &dyn Fn(&Variety) -> bool| real.iter().filter(|v| f(v)).count();
        let lines: Vec<&str> = real.iter().flat_map(|v| v.mod_text()).collect();
        let bare: usize = real.iter().flat_map(|v| v.mods.iter()).map(|m| m.text.hidden.len()).sum();
        println!(
            "details in {:.1?} · with mods {} · with skills {} · with spawns {} · mod lines {} ({} hidden stats)",
            started.elapsed(),
            count(&|v| !v.mods.is_empty()),
            count(&|v| !v.skills.is_empty()),
            count(&|v| !v.spawns.is_empty()),
            lines.len(),
            bare
        );
        for v in real.iter().filter(|v| !v.spawns.is_empty() && !v.skills.is_empty()).step_by(400).take(4) {
            println!("== {} ({})", v.label(), v.id);
            for m in v.mods.iter().take(4) {
                println!("  mod [{}] {} {:?} hidden {:?}", m.list, m.id, m.text.lines, m.text.hidden);
            }
            for s in v.skills.iter().take(3) {
                println!("  skill {} {:?} cast {} cd {:?} {:?}", s.id, s.name, s.cast_time, s.cooldown, s.text.lines.iter().take(3).collect::<Vec<_>>());
            }
            for s in v.spawns.iter().take(4) {
                println!("  spawn {} lvl {} {} {:?}", s.area, s.level, s.how, s.pack);
            }
        }
        let mut sample: Vec<&str> = lines.clone();
        sample.sort();
        sample.dedup();
        for l in sample.iter().step_by((sample.len() / 12).max(1)) {
            println!("  line: {}", l.replace('\n', " / "));
        }
        let skill_lines: Vec<&String> = real.iter().flat_map(|v| v.skills.iter()).flat_map(|s| s.text.lines.iter()).collect();
        println!("skill lines {}: {:?}", skill_lines.len(), skill_lines.iter().take(5).collect::<Vec<_>>());
        assert!(real.len() > 100);
        assert!(count(&|v| v.life > 0) * 10 > real.len() * 9, "life multipliers look misread");

        // The first area each is found in names the `.env` its model is lit with, and that file reads.
        let lit = count(&|v| v.first_lit_spawn().is_some());
        let mut envs: Vec<&str> = real.iter().filter_map(|v| v.first_lit_spawn()).map(|s| s.environment.as_str()).collect();
        envs.sort();
        envs.dedup();
        let read = envs.iter().filter(|e| fetch(&crate::ui::links::normalize(e)).is_some_and(|b| crate::parsers::env::Environment::parse(&crate::parsers::utils::decode_text_lossy(&b)).is_some())).count();
        println!("lit by their first area {} of {} found somewhere · {} .env files, {} read · e.g. {:?}", lit, count(&|v| !v.spawns.is_empty()), envs.len(), read, envs.iter().take(3).collect::<Vec<_>>());
        assert!(lit * 10 > count(&|v| !v.spawns.is_empty()) * 8, "few areas name an environment");
        assert!(read * 10 > envs.len() * 9, "{} of {} .env files read", read, envs.len());
        let sample: Vec<&&str> = envs.iter().step_by((envs.len() / 6).max(1)).collect();
        let cubed = sample.iter().filter(|e| crate::ui::mesh_preview::lighting::Lighting::load(&crate::ui::links::normalize(e), &|p: &str| fetch(p)).is_some_and(|l| l.diffuse.is_some() && l.specular.is_some())).count();
        println!("{} of {} sampled areas light with both cubes", cubed, sample.len());
        assert!(cubed * 2 > sample.len(), "few sampled areas' cubes decode");
        let common = catalog.common_light.as_ref().expect("an area most are found in");
        let common_lit = crate::ui::mesh_preview::lighting::Lighting::load(&crate::ui::links::normalize(&common.environment), &|p: &str| fetch(p));
        println!("found nowhere, lit as in {} ({}) · cubes {:?}", common.area, common.environment, common_lit.as_ref().map(|l| (l.diffuse.is_some(), l.specular.is_some())));
        assert!(common_lit.is_some_and(|l| l.diffuse.is_some() && l.specular.is_some()), "the common area's light does not read");
    }
}
