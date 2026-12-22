//! What a variety does and where it is met: its mods with their stat text,
//! its skills, and the areas and packs that spawn it. Read for every variety
//! at once, after the list, since the stat text needs the description files.

use super::{Catalog, Variety};
use crate::dat::csd::CsdFile;
use crate::dat::relational::{FileSource, RelationalReader, Row};
use crate::dat::stat_translation::TranslationLookup;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// A mod the variety has, and which of its lists it sits in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModLine {
    pub list: &'static str,
    /// Its row in `Mods`.
    pub row: usize,
    pub id: String,
    pub name: String,
    pub text: Text,
}

/// Stats as the game words them, and those it has no words for, which it never shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Text {
    pub lines: Vec<String>,
    /// `stat_id value`.
    pub hidden: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Skill {
    /// Its row in `GrantedEffects`.
    pub row: usize,
    pub id: String,
    /// The active skill's displayed name; empty where it has none.
    pub name: String,
    pub description: String,
    /// The action it plays (`Animation`'s id, such as `MeleeCombo`), then the ones it falls back on, which the variety's action files turn into a clip; empty where it names none.
    pub animations: Vec<String>,
    /// Milliseconds.
    pub cast_time: i64,
    /// The first level's cooldown, in milliseconds.
    pub cooldown: Option<i64>,
    pub text: Text,
}

/// One place the variety turns up, and how.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Spawn {
    pub area: String,
    pub area_id: String,
    pub level: i64,
    /// `pack`, `pack boss`, `pack extra`, `area monster` or `area boss`.
    pub how: &'static str,
    pub pack: Option<String>,
    /// The `.env` the area is drawn with, empty when its row names none.
    pub environment: String,
}

/// The mod lists of `MonsterVarieties`, under either game's names.
const MOD_LISTS: [(&str, [&str; 2]); 6] = [
    ("mods", ["Mods", "ModsKeys"]),
    ("mods 2", ["Mods2", "ModsKeys2"]),
    ("special", ["Special_Mods", "Special_ModsKeys"]),
    ("part 1", ["Part1_Mods", "Part1_ModsKeys"]),
    ("part 2", ["Part2_Mods", "Part2_ModsKeys"]),
    ("endgame", ["Endgame_Mods", "Endgame_ModsKeys"]),
];

impl Catalog {
    /// Fills in every variety's mods, skills and spawns.
    pub fn read_details(&mut self, source: &dyn FileSource, schema: &crate::dat::schema::Schema, is_poe2: bool) -> Result<(), String> {
        let tables = RelationalReader::new(source, schema, is_poe2);
        let varieties = tables.table("MonsterVarieties").ok_or("MonsterVarieties is not in this install or the schema")?;
        let texts = Descriptions::new(source, is_poe2);
        let mut mods: HashMap<usize, ModLine> = HashMap::new();
        let mut skills: HashMap<usize, Skill> = HashMap::new();
        let mod_lists: Vec<(&'static str, &'static str)> = MOD_LISTS.iter().filter_map(|(list, names)| varieties.pick(names).map(|c| (*list, c))).collect();
        let skill_column = varieties.pick(&["GrantedEffects", "GrantedEffectsKeys"]);
        let cooldowns = first_cooldowns(&tables);
        let mut spawns = spawns(&tables);
        for variety in self.varieties.iter_mut() {
            let Some(row) = varieties.row(variety.row) else { continue };
            variety.mods.clear();
            for (list, column) in &mod_lists {
                for m in tables.deref_list(row, column) {
                    let line = mods.entry(m.index).or_insert_with(|| read_mod(&tables, &texts, m.row()));
                    variety.mods.push(ModLine { list, ..line.clone() });
                }
            }
            variety.skills = skill_column
                .map(|c| tables.deref_list(row, c))
                .unwrap_or_default()
                .into_iter()
                .map(|e| skills.entry(e.index).or_insert_with(|| read_skill(&tables, &texts, e.row(), cooldowns.get(&e.index).copied())).clone())
                .collect();
            variety.spawns = spawns.remove(&variety.row).unwrap_or_default();
        }
        // An area with its sun turned off (a refuge, a cave) lights only from its cubes, so the one most are found in that has a sun.
        let has_sun = |env: &str| {
            let text = source.fetch(&crate::ui::links::normalize(env)).map(|b| crate::parsers::utils::decode_text_lossy(&b));
            text.and_then(|t| crate::parsers::env::Environment::parse(&t)).is_some_and(|e| e.light.iter().any(|c| *c > 0.0))
        };
        self.common_light = most_common_light(&self.varieties, has_sun);
        self.details_read = true;
        Ok(())
    }
}

impl Catalog {
    /// The place whose `.env` lights the variety's model, and whether it is one the variety is found in: else the one most are.
    pub fn light_for<'a>(&'a self, variety: &'a Variety) -> Option<(&'a Spawn, bool)> {
        variety.first_lit_spawn().map(|s| (s, true)).or_else(|| self.common_light.as_ref().map(|s| (s, false)))
    }
}

/// The place whose `.env` the most varieties are found under, each counted once for each `.env`, of those `usable` takes;
/// ties go to the first by name.
pub(super) fn most_common_light(varieties: &[Variety], usable: impl Fn(&str) -> bool) -> Option<Spawn> {
    let mut counts: HashMap<&str, (usize, &Spawn)> = HashMap::new();
    for variety in varieties {
        let mut seen = HashSet::new();
        for spawn in variety.spawns.iter().filter(|s| !s.environment.is_empty()) {
            if seen.insert(spawn.environment.as_str()) {
                counts.entry(spawn.environment.as_str()).or_insert((0, spawn)).0 += 1;
            }
        }
    }
    let mut ranked: Vec<(&str, (usize, &Spawn))> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then_with(|| a.0.cmp(b.0)));
    ranked.into_iter().find(|(env, _)| usable(env)).map(|(_, (_, spawn))| spawn.clone())
}

impl Variety {
    /// The first place it turns up, the lowest level first, whose area names a `.env` to light it with.
    pub fn first_lit_spawn(&self) -> Option<&Spawn> {
        self.spawns.iter().find(|s| !s.environment.is_empty())
    }

    /// Lines of every mod, for a quick look in the list's search.
    pub fn mod_text(&self) -> impl Iterator<Item = &str> {
        self.mods.iter().flat_map(|m| m.text.lines.iter().map(String::as_str))
    }
}

fn read_mod(tables: &RelationalReader<'_>, texts: &Descriptions<'_>, row: Row<'_>) -> ModLine {
    let mut ids = Vec::new();
    let mut values = Vec::new();
    for i in 1..=8 {
        let (stat, value) = (format!("Stat{}", i), format!("Stat{}Value", i));
        if !row.table.has_col(&stat) {
            break;
        }
        let Some(id) = tables.deref_id(row, &stat) else { continue };
        let v = row.interval(&value).map(|(lo, _)| lo).unwrap_or_else(|| row.int(&value));
        ids.push(id);
        values.push(v as i32);
    }
    let text = texts.text("monster_stat_descriptions", &ids, &values);
    ModLine { list: "", row: row.index, id: row.id().to_string(), name: row.string("Name"), text }
}

fn read_skill(tables: &RelationalReader<'_>, texts: &Descriptions<'_>, row: Row<'_>, cooldown: Option<i64>) -> Skill {
    let active = row.table.pick(&["ActiveSkill", "ActiveSkillsKey"]).and_then(|c| tables.deref(row, c));
    let (name, description, file) = active
        .as_ref()
        .map(|a| {
            let a = a.row();
            (a.string("DisplayedName"), a.string("Description"), a.string("StatDescription"))
        })
        .unwrap_or_default();
    // A PoE 2 effect keeps its constant stats in its stat set; a PoE 1 one on each level.
    let (ids, values) = match tables.deref(row, "StatSet") {
        Some(set) => {
            let set = set.row();
            (tables.deref_list_ids(set, "ConstantStats"), set.list_int("ConstantStatsValues").into_iter().map(|v| v as i32).collect())
        }
        None => (Vec::new(), Vec::new()),
    };
    let file = if file.is_empty() { "monster_stat_descriptions".to_string() } else { file };
    let animations = animation_chain(tables, row);
    Skill { row: row.index, id: row.id().to_string(), name, description, animations, cast_time: row.int("CastTime"), cooldown, text: texts.text(&file, &ids, &values) }
}

/// The effect's action, then each one it falls back on through `Animation.Mainhand_AnimationKey`.
/// The column is named for the main hand, but the game's own rows use it as the parent: `MeleeCombo` and `MeleeFire` point at `Melee`, `SpellProjectileLightning` at `SpellProjectile`.
fn animation_chain(tables: &RelationalReader<'_>, effect: Row<'_>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut at = tables.deref(effect, "Animation");
    while let Some(animation) = at {
        let id = animation.id();
        if id.is_empty() || out.iter().any(|o| *o == id) || out.len() >= 8 {
            break;
        }
        out.push(id);
        at = tables.deref(animation.row(), "Mainhand_AnimationKey");
    }
    out
}

/// Each effect's cooldown at its lowest level, where it has one.
fn first_cooldowns(tables: &RelationalReader<'_>) -> HashMap<usize, i64> {
    let mut out: HashMap<usize, (i64, i64)> = HashMap::new();
    let Some(levels) = tables.table("GrantedEffectsPerLevel") else { return HashMap::new() };
    let Some(effect) = levels.pick(&["GrantedEffect", "GrantedEffectsKey"]) else { return HashMap::new() };
    for row in levels.rows() {
        let (Some(key), level, cooldown) = (row.key(effect), row.int("Level"), row.int("Cooldown")) else { continue };
        let slot = out.entry(key).or_insert((i64::MAX, 0));
        if level < slot.0 {
            *slot = (level, cooldown);
        }
    }
    out.into_iter().filter(|(_, (_, c))| *c > 0).map(|(k, (_, c))| (k, c)).collect()
}

/// Where each variety (by row) turns up: in packs and the areas those packs fill, and in areas that name it directly.
fn spawns(tables: &RelationalReader<'_>) -> HashMap<usize, Vec<Spawn>> {
    let mut out: HashMap<usize, Vec<Spawn>> = HashMap::new();
    let Some(areas) = tables.table("WorldAreas") else { return out };
    let area_tags = areas.pick(&["Tags", "TagsKeys"]);
    let area_env = areas.pick(&["Environment", "EnvironmentsKey"]);
    let place = |area: Row<'_>| -> Option<(String, String, i64, String)> {
        let name = area.str("Name");
        if name.is_empty() || name == "NULL" || name.contains("DNT") {
            return None;
        }
        let is_map = area.bool("IsMapArea") || area_tags.is_some_and(|c| tables.deref_list_ids(area, c).iter().any(|t| t == "map"));
        let act = area.int("Act");
        let shown = match (is_map, act) {
            (true, _) => format!("{} (Map)", name),
            (false, 1..=9) => format!("{} (Act {})", name, act),
            _ => name.to_string(),
        };
        let environment = area_env.and_then(|c| tables.deref(area, c)).map(|e| e.row().str("Base_ENVFile").trim().to_string()).unwrap_or_default();
        Some((shown, area.id().to_string(), area.int("AreaLevel"), environment))
    };
    // The areas each pack fills: its own list, and the endgame maps that name it.
    let mut pack_areas: HashMap<usize, Vec<usize>> = HashMap::new();
    let packs = tables.table("MonsterPacks");
    if let Some(packs) = &packs {
        if let Some(column) = packs.pick(&["WorldAreas", "WorldAreasKeys"]) {
            for pack in packs.rows() {
                pack_areas.entry(pack.index).or_default().extend(pack.list_keys(column));
            }
        }
    }
    if let Some(maps) = tables.table("EndgameMaps") {
        if let (Some(area), Some(native)) = (maps.pick(&["WorldArea"]), maps.pick(&["MonsterPacks", "NativePacks"])) {
            for map in maps.rows() {
                let Some(target) = tables.deref(map, area) else { continue };
                let Some(at) = areas.by_id(target.row().id()).map(|r| r.index) else { continue };
                for pack in map.list_keys(native) {
                    pack_areas.entry(pack).or_default().push(at);
                }
            }
        }
    }
    let mut add = |variety: usize, how: &'static str, pack: Option<&str>, area: usize| {
        let Some((shown, id, level, environment)) = areas.row(area).and_then(place) else { return };
        out.entry(variety).or_default().push(Spawn { area: shown, area_id: id, level, how, pack: pack.map(str::to_string), environment });
    };
    if let (Some(packs), Some(entries)) = (&packs, tables.table("MonsterPackEntries")) {
        let mut members: Vec<(usize, &'static str, usize)> = Vec::new();
        for entry in entries.rows() {
            if let (Some(pack), Some(variety)) = (entry.key("MonsterPacksKey"), entry.key("MonsterVarietiesKey")) {
                members.push((pack, "pack", variety));
            }
        }
        for pack in packs.rows() {
            for (how, names) in [("pack boss", ["BossMonsters", "BossMonster_MonsterVarietiesKeys"]), ("pack extra", ["AdditionalMonsters", "AdditionalMonsters"])] {
                if let Some(column) = packs.pick(&names) {
                    members.extend(pack.list_keys(column).into_iter().map(|v| (pack.index, how, v)));
                }
            }
        }
        for (pack, how, variety) in members {
            let id = packs.row(pack).map(|p| p.id().to_string());
            for &area in pack_areas.get(&pack).into_iter().flatten() {
                add(variety, how, id.as_deref(), area);
            }
        }
    }
    for (how, names) in [("area boss", ["Bosses_MonsterVarietiesKeys", "Bosses"]), ("area monster", ["Monsters_MonsterVarietiesKeys", "Monsters"])] {
        let Some(column) = areas.pick(&names) else { continue };
        for area in areas.rows() {
            for variety in area.list_keys(column) {
                add(variety, how, None, area.index);
            }
        }
    }
    for list in out.values_mut() {
        list.sort_by(|a, b| a.level.cmp(&b.level).then_with(|| a.area.cmp(&b.area)).then_with(|| a.how.cmp(b.how)));
        let mut seen = HashSet::new();
        list.retain(|s| seen.insert((s.area_id.clone(), s.how)));
    }
    out
}

/// Stat text by description file, each with what it includes folded in first so its own wording wins.
struct Descriptions<'a> {
    source: &'a dyn FileSource,
    dir: &'static str,
    ext: &'static str,
    files: RefCell<HashMap<String, Option<Rc<CsdFile>>>>,
    lookups: RefCell<HashMap<String, Rc<TranslationLookup>>>,
}

impl<'a> Descriptions<'a> {
    fn new(source: &'a dyn FileSource, is_poe2: bool) -> Self {
        const POE1_DIR: &str = "Metadata/StatDescriptions/";
        let (dir, ext) = match is_poe2 {
            true => ("Data/StatDescriptions/", ".csd"),
            false if source.fetch(&format!("{}stat_descriptions.csd", POE1_DIR)).is_some() => (POE1_DIR, ".csd"),
            false => (POE1_DIR, ".txt"),
        };
        Self { source, dir, ext, files: Default::default(), lookups: Default::default() }
    }

    /// The stats' text from `file` over the main description file; a stat neither describes is kept bare, with its value.
    fn text(&self, file: &str, ids: &[String], values: &[i32]) -> Text {
        if ids.is_empty() {
            return Text::default();
        }
        let lookup = self.lookup(file);
        let detailed = lookup.translate_detailed(ids, values);
        // A description that prints nothing for these values still covers its stats.
        let covered: HashSet<&str> = detailed.iter().flat_map(|l| l.ids.iter().map(String::as_str)).collect();
        Text {
            lines: detailed.iter().map(|l| crate::data_export::modules::mods::display_text(&l.text)).filter(|t| !t.is_empty()).collect(),
            hidden: ids.iter().zip(values).filter(|(id, _)| !covered.contains(id.as_str())).map(|(id, v)| format!("{} {}", id, v)).collect(),
        }
    }

    fn lookup(&self, file: &str) -> Rc<TranslationLookup> {
        let key = self.path(file).to_ascii_lowercase();
        if let Some(hit) = self.lookups.borrow().get(&key) {
            return hit.clone();
        }
        // The main file describes most stats; the named one's own wording, laid down after, wins.
        let mut chain = Vec::new();
        let mut seen = HashSet::new();
        self.collect("stat_descriptions", &mut chain, &mut seen);
        self.collect(file, &mut chain, &mut seen);
        let lookup = Rc::new(TranslationLookup::build_shared(&chain));
        self.lookups.borrow_mut().insert(key, lookup.clone());
        lookup
    }

    /// A file named bare, with either extension, under the folder, or by its full path, as a path in this game's folder.
    fn path(&self, file: &str) -> String {
        let name = file.trim_end_matches(".csd").trim_end_matches(".txt");
        let tail = name.rsplit_once("StatDescriptions/").map(|(_, t)| t).unwrap_or(name);
        format!("{}{}{}", self.dir, tail, self.ext)
    }

    fn collect(&self, file: &str, out: &mut Vec<Rc<CsdFile>>, seen: &mut HashSet<String>) {
        let path = self.path(file);
        let key = path.to_ascii_lowercase();
        if !seen.insert(key.clone()) {
            return;
        }
        let cached = self.files.borrow().get(&key).cloned();
        let parsed = cached.unwrap_or_else(|| {
            let parsed = self.source.fetch(&path).and_then(|bytes| crate::dat::csd::parse_csd(&bytes, &path).ok()).map(Rc::new);
            self.files.borrow_mut().insert(key, parsed.clone());
            parsed
        });
        let Some(parsed) = parsed else { return };
        for include in &parsed.includes {
            self.collect(include, out, seen);
        }
        out.push(parsed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn description_files_are_named_in_this_games_folder() {
        let none = |_: &str| -> Option<Vec<u8>> { None };
        let texts = Descriptions::new(&none, true);
        for name in ["monster_stat_descriptions", "monster_stat_descriptions.csd", "Metadata/StatDescriptions/monster_stat_descriptions.txt", "Data/StatDescriptions/monster_stat_descriptions"] {
            assert_eq!(texts.path(name), "Data/StatDescriptions/monster_stat_descriptions.csd", "{}", name);
        }
        assert_eq!(texts.path("specific_skill_stat_descriptions/foo"), "Data/StatDescriptions/specific_skill_stat_descriptions/foo.csd");
    }

    #[test]
    fn stats_no_file_describes_are_shown_bare() {
        let none = |_: &str| -> Option<Vec<u8>> { None };
        let texts = Descriptions::new(&none, true);
        let text = texts.text("monster_stat_descriptions", &["base_cold_damage_resistance_%".to_string()], &[40]);
        assert_eq!(text, Text { lines: Vec::new(), hidden: vec!["base_cold_damage_resistance_% 40".to_string()] });
        assert_eq!(texts.text("monster_stat_descriptions", &[], &[]), Text::default());
    }
}

