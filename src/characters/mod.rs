//! Player classes and NPCs as the tables describe them: who each one is, what
//! it is drawn with and its base numbers, read once into plain data a viewer
//! can keep and hand between threads.

use crate::dat::relational::{FileSource, RelationalReader};
use crate::dat::schema::Schema;
use crate::monsters::Item;

/// One ascendancy a class can take.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ascendancy {
    pub row: usize,
    pub id: String,
    pub name: String,
    pub flavour: String,
    /// Kept in the tables but not offered in the game.
    pub disabled: bool,
}

/// One row of `Characters`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Player {
    pub row: usize,
    pub id: String,
    pub name: String,
    /// Its `.ao`, which dresses the body in the class's outfit.
    pub object: String,
    pub acts: Vec<String>,
    pub gender: String,
    pub description: String,
    pub traits: String,
    pub life: i64,
    pub mana: i64,
    pub strength: i64,
    pub dexterity: i64,
    pub intelligence: i64,
    /// Unarmed: milliseconds between attacks, damage and reach.
    pub weapon_speed: i64,
    pub damage: (i64, i64),
    pub attack_distance: i64,
    pub size: i64,
    /// The weapons it starts with, by `BaseItemTypes` row, name and id.
    pub start_weapons: Vec<(usize, String, String)>,
    /// The start weapons as they are held: `(role, socket, file)`.
    pub items: Vec<Item>,
    pub start_gem: String,
    pub ascendancies: Vec<Ascendancy>,
}

/// A line an NPC speaks, from `NPCTextAudio`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    pub row: usize,
    pub id: String,
    pub text: String,
}

/// One row of `NPCs`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Npc {
    pub row: usize,
    /// Also its object's path, without the extension.
    pub id: String,
    pub name: String,
    pub short_name: String,
    /// 0 when no act claims it.
    pub act: i64,
    pub kind: String,
    pub gender: String,
    pub portrait: String,
    pub shop: String,
    pub dialogue_style: String,
    pub master: String,
    pub audio: usize,
    /// The object type the table names beside the id: a shared base, or the object it is really drawn as.
    pub metadata: String,
    /// Filled in by [`Catalog::read_details`]: the `.ao` its object type names, and the files read to find it.
    pub object: Option<String>,
    pub object_chain: Vec<String>,
    /// The other row of the same name whose model it is shown with, when its own object names none.
    pub borrowed_from: Option<String>,
    pub talk: usize,
    pub lines: Vec<Line>,
}

impl Npc {
    /// Ids the client keeps for inscriptions, tests and tools rather than someone a player meets.
    pub fn is_placeholder(&self) -> bool {
        const MARKERS: [&str; 5] = ["Test", "TEMP", "DNT", "/Info/", "Glyph"];
        self.name.trim().is_empty() || self.name.starts_with('[') || self.metadata.contains("Glyph") || self.object_chain.iter().any(|f| f.contains("GlyphBase")) || MARKERS.iter().any(|m| self.id.contains(m) || self.name.contains(m))
    }

    pub fn label(&self) -> &str {
        if self.name.trim().is_empty() { &self.id } else { &self.name }
    }

    /// The objects it may be drawn as, in the order tried: its own id, then the object the table names beside it,
    /// unless that is only a base every NPC shares.
    fn objects(&self) -> Vec<String> {
        let mut out = vec![self.id.clone()];
        let base = self.metadata.eq_ignore_ascii_case("Metadata/NPC/NPC") || self.metadata.to_ascii_lowercase().contains("glyphbase");
        if !self.metadata.is_empty() && !base && !self.metadata.eq_ignore_ascii_case(&self.id) {
            out.push(self.metadata.clone());
        }
        out
    }
}

/// Every class and NPC, in table order.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub players: Vec<Player>,
    pub npcs: Vec<Npc>,
    /// Whether each NPC's model and lines have been read.
    pub details_read: bool,
    pub details_problem: Option<String>,
}

/// Reads a batch of files at once, `None` for each that is not there.
pub type ReadMany<'a> = dyn Fn(&[String]) -> Vec<Option<Vec<u8>>> + 'a;
/// What an object type says: the `.ao` it names, if any, and the file it extends.
type ObjectType = (Option<String>, Option<String>);

/// What a weapon class is held in: the main hand and, for a second weapon, the off hand.
const HANDS: [(&str, &str); 2] = [("main hand", "R_Weapon"), ("off hand", "L_Weapon")];

impl Catalog {
    pub fn read(source: &dyn FileSource, schema: &Schema, is_poe2: bool) -> Result<Self, String> {
        let tables = RelationalReader::new(source, schema, is_poe2);
        let characters = tables.table("Characters").ok_or("Characters is not in this install or the schema")?;
        if characters.fit.is_broken() {
            return Err(format!("Characters does not fit the schema: {}", characters.fit.summary()));
        }
        let visuals = tables.table("ItemVisualIdentity").filter(|t| !t.fit.is_broken());
        let ascendancies = tables.table("Ascendancy").filter(|t| !t.fit.is_broken());
        let players = characters
            .rows()
            .filter(|row| !row.id().is_empty())
            .map(|row| {
                let start_weapons: Vec<(usize, String, String)> = tables.deref_list(row, "StartWeapons").iter().map(|r| (r.index, r.row().string("Name"), r.id())).collect();
                let items = tables
                    .deref_list(row, "StartWeapons")
                    .iter()
                    .zip(HANDS)
                    .filter_map(|(base, (role, socket))| {
                        // A bow is held in the left hand, the right drawing the string.
                        let (role, socket) = if tables.deref_id(base.row(), "ItemClass").as_deref() == Some("Bow") { ("bow hand", "L_Weapon") } else { (role, socket) };
                        let visual = visuals.as_deref()?.row(base.row().key("ItemVisualIdentity")?)?;
                        let file = [visual.str("AOFile2"), visual.str("AOFile")].into_iter().find(|f| !f.is_empty())?;
                        Some((role, socket.to_string(), file.to_string()))
                    })
                    .collect();
                let classes = ascendancies
                    .as_deref()
                    .map(|t| {
                        t.rows()
                            .filter(|a| a.key("Character") == Some(row.index) && !a.str("Name").is_empty())
                            .map(|a| Ascendancy { row: a.index, id: a.id().to_string(), name: a.string("Name"), flavour: a.string("FlavourText"), disabled: a.bool("Disabled") })
                            .collect()
                    })
                    .unwrap_or_default();
                Player {
                    row: row.index,
                    id: row.id().to_string(),
                    name: row.string("Name"),
                    object: row.string("AOFile"),
                    acts: [row.string("ACTFile")].into_iter().filter(|a| !a.is_empty()).collect(),
                    gender: row.string("Gender"),
                    description: row.string("Description"),
                    traits: row.string("TraitDescription"),
                    life: row.int("BaseMaxLife"),
                    mana: row.int("BaseMaxMana"),
                    strength: row.int("BaseStrength"),
                    dexterity: row.int("BaseDexterity"),
                    intelligence: row.int("BaseIntelligence"),
                    weapon_speed: row.int("WeaponSpeed"),
                    damage: (row.int("MinDamage"), row.int("MaxDamage")),
                    attack_distance: row.int("MaxAttackDistance"),
                    size: row.int("CharacterSize"),
                    start_weapons,
                    items,
                    start_gem: tables.deref(row, "StartSkillGem").map(|g| g.row().string("Name")).unwrap_or_default(),
                    ascendancies: classes,
                }
            })
            .collect();
        let npcs = match tables.table("NPCs").filter(|t| !t.fit.is_broken()) {
            None => Vec::new(),
            Some(table) => table
                .rows()
                .filter(|row| !row.id().is_empty())
                .map(|row| Npc {
                    row: row.index,
                    id: row.id().to_string(),
                    name: row.string("Name"),
                    short_name: row.string("ShortName"),
                    act: row.int("Act"),
                    kind: tables.deref_id(row, "NPCType").unwrap_or_default(),
                    gender: row.string("Gender"),
                    portrait: tables.deref(row, "Portrait").map(|p| p.row().string("PortraitFile")).unwrap_or_default(),
                    shop: tables.deref_id(row, "ShopSet").unwrap_or_default(),
                    dialogue_style: tables.deref_id(row, "DialogueStyle").unwrap_or_default(),
                    master: tables.deref_id(row, "NPCMasterKey").unwrap_or_default(),
                    audio: row.list_keys("NPCAudios1").len() + row.list_keys("NPCAudios2").len(),
                    metadata: row.string("Metadata"),
                    ..Default::default()
                })
                .collect(),
        };
        Ok(Self { players, npcs, details_read: false, details_problem: None })
    }

    /// Each NPC's model, through its object type's `Animated` component, and what it says. `many` reads a batch of
    /// files at once and `exists` asks the index whether a file is there.
    pub fn read_details(&mut self, source: &dyn FileSource, many: &ReadMany<'_>, exists: &dyn Fn(&str) -> bool, schema: &Schema, is_poe2: bool) -> Result<(), String> {
        let candidates: Vec<Vec<String>> = self.npcs.iter().map(Npc::objects).collect();
        let mut objects = ObjectCache::default();
        objects.read_all(candidates.iter().flatten().map(|c| format!("{}.ot", c)).collect(), many);
        for (npc, candidates) in self.npcs.iter_mut().zip(&candidates) {
            for candidate in candidates {
                let (object, chain) = objects.model(candidate, exists);
                npc.object_chain.extend(chain);
                if object.is_some() {
                    npc.object = object;
                    break;
                }
            }
        }
        let tables = RelationalReader::new(source, schema, is_poe2);
        // One that is a monster is drawn as its variety is.
        if let Some(varieties) = tables.table("MonsterVarieties").filter(|t| !t.fit.is_broken()) {
            for (npc, candidates) in self.npcs.iter_mut().zip(&candidates).filter(|(n, _)| n.object.is_none()) {
                npc.object = candidates.iter().filter_map(|c| varieties.by_id(c)).find_map(|v| v.list_str("AOFiles").into_iter().find(|f| !f.is_empty()));
            }
        }
        // One whose object names no model, as many placed for a scene do, is shown as another of the same name.
        let mut drawn: std::collections::HashMap<String, (String, String)> = std::collections::HashMap::new();
        for npc in self.npcs.iter().filter(|n| !n.name.trim().is_empty()) {
            if let Some(object) = &npc.object {
                drawn.entry(npc.name.clone()).or_insert_with(|| (object.clone(), npc.id.clone()));
            }
        }
        for npc in self.npcs.iter_mut().filter(|n| n.object.is_none()) {
            if let Some((object, id)) = drawn.get(&npc.name) {
                npc.object = Some(object.clone());
                npc.borrowed_from = Some(id.clone());
            }
        }
        let by_row: std::collections::HashMap<usize, usize> = self.npcs.iter().enumerate().map(|(at, n)| (n.row, at)).collect();
        if let Some(talk) = tables.table("NPCTalk").filter(|t| !t.fit.is_broken()) {
            for row in talk.rows() {
                if let Some(&at) = row.key("NPCKey").and_then(|k| by_row.get(&k)) {
                    self.npcs[at].talk += 1;
                }
            }
        }
        if let Some(lines) = tables.table("NPCTextAudio").filter(|t| !t.fit.is_broken()) {
            for row in lines.rows() {
                let text = row.string("Text");
                if text.trim().is_empty() {
                    continue;
                }
                for key in row.list_keys("NPCs") {
                    if let Some(&at) = by_row.get(&key) {
                        self.npcs[at].lines.push(Line { row: row.index, id: row.id().to_string(), text: text.clone() });
                    }
                }
            }
        }
        self.details_read = true;
        Ok(())
    }
}

/// Object types already read, by lower-case path: the `.ao` each names, if any, and the parent it extends; `None`
/// for a file that is not there.
#[derive(Default)]
struct ObjectCache {
    read: std::collections::HashMap<String, Option<ObjectType>>,
}

impl ObjectCache {
    /// Reads `paths` and every object type they extend, a level of the chains at a time.
    fn read_all(&mut self, paths: Vec<String>, many: &ReadMany<'_>) {
        let mut wanted = paths;
        for _ in 0..12 {
            let mut todo: Vec<String> = wanted.into_iter().filter(|p| !self.read.contains_key(&p.to_ascii_lowercase())).collect();
            todo.sort_by_key(|p| p.to_ascii_lowercase());
            todo.dedup_by_key(|p| p.to_ascii_lowercase());
            if todo.is_empty() {
                return;
            }
            wanted = Vec::new();
            for (path, bytes) in todo.iter().zip(many(&todo)) {
                let read = bytes.map(|b| animated_and_parent(&crate::parsers::utils::decode_text_lossy(&b), path));
                if let Some((_, Some(parent))) = &read {
                    wanted.push(parent.clone());
                }
                self.read.insert(path.to_ascii_lowercase(), read);
            }
        }
    }

    /// The `.ao` the object at `id` is drawn with: the nearest `Animated { animated_object }` up its `extends` chain,
    /// else, as the game takes an `Animated` that names none, the `.ao` beside its object type. Also each object type
    /// on the way.
    fn model(&self, id: &str, exists: &dyn Fn(&str) -> bool) -> (Option<String>, Vec<String>) {
        let mut chain = Vec::new();
        let mut path = format!("{}.ot", id);
        for _ in 0..12 {
            let Some(Some((object, parent))) = self.read.get(&path.to_ascii_lowercase()) else { break };
            chain.push(path.clone());
            if object.is_some() {
                return (object.clone(), chain);
            }
            match parent {
                Some(next) => path = next.clone(),
                None => break,
            }
        }
        let same = format!("{}.ao", id);
        (exists(&same).then_some(same), chain)
    }
}

/// An object type's `Animated { animated_object }` and the file it extends.
fn animated_and_parent(text: &str, path: &str) -> ObjectType {
    let doc = crate::parsers::object_dsl::parse(text);
    let object = doc
        .components
        .iter()
        .filter(|c| c.name.eq_ignore_ascii_case("Animated"))
        .flat_map(|c| c.props.iter())
        .find(|p| p.key == "animated_object" && !p.value.trim().is_empty())
        .map(|p| p.value.trim().to_string());
    let parent = doc.extends.as_deref().filter(|e| !e.eq_ignore_ascii_case("nothing")).map(|e| crate::parsers::object_dsl::resolve_extends(e, path));
    (object, parent)
}

/// The labels the NPC list's act filter offers: act 0 is no act.
pub fn act_label(act: i64) -> String {
    match act {
        0 => "No act".to_string(),
        a if a < 0 => "Unknown".to_string(),
        a => format!("Act {}", a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The model is the nearest `animated_object` up the `extends` chain, else the `.ao` beside the object type; the
    /// chain is kept, and the object the table names beside the id is tried after it.
    #[test]
    fn an_npc_model_is_found_up_its_object_types() {
        let files: std::collections::HashMap<&str, &str> = [
            ("metadata/npc/a/renlyintro.ot", "version 3\nextends \"Metadata/NPC/A/Renly\"\n\nPositioned\n{\n}\n"),
            ("metadata/npc/a/renly.ot", "version 3\nextends \"Metadata/NPC/NPC\"\n\nAnimated\n{\n\tanimated_object = \"Metadata/NPC/A/renly.ao\"\n}\n"),
            ("metadata/npc/npc.ot", "version 3\nextends \"nothing\"\n"),
            ("metadata/npc/a/doryani.ot", "version 3\nextends \"nothing\"\n\nAnimated {}\n"),
            ("metadata/monsters/npc/doryanisummon.ot", "version 3\nAnimated\n{\n\tanimated_object = \"Metadata/NPC/A/Doryani.ao\"\n}\n"),
        ]
        .into_iter()
        .collect();
        let many = |paths: &[String]| paths.iter().map(|p| files.get(p.to_ascii_lowercase().as_str()).map(|t| t.as_bytes().to_vec())).collect();
        let exists = |p: &str| ["Metadata/NPC/A/Doryani.ao", "Metadata/Pet/Cat.ao"].contains(&p);
        let npc = |id: &str, metadata: &str| Npc { id: id.into(), metadata: metadata.into(), ..Default::default() };
        let mut catalog = Catalog {
            npcs: vec![npc("Metadata/NPC/A/RenlyIntro", "Metadata/NPC/NPC"), npc("Metadata/NPC/Nobody", ""), npc("Metadata/Pet/Cat", ""), npc("Metadata/NPC/A/Doryani", ""), npc("Metadata/NPC/A/DoryaniSummon", "Metadata/Monsters/NPC/DoryaniSummon")],
            ..Default::default()
        };
        let mut cache = ObjectCache::default();
        cache.read_all(catalog.npcs.iter().flat_map(Npc::objects).map(|c| format!("{}.ot", c)).collect(), &many);
        let found: Vec<Option<String>> = catalog.npcs.iter().map(|n| n.objects().iter().find_map(|c| cache.model(c, &exists).0)).collect();
        assert_eq!(found, [Some("Metadata/NPC/A/renly.ao".to_string()), None, Some("Metadata/Pet/Cat.ao".to_string()), Some("Metadata/NPC/A/Doryani.ao".to_string()), Some("Metadata/NPC/A/Doryani.ao".to_string())]);
        assert_eq!(cache.model("Metadata/NPC/A/RenlyIntro", &exists).1, ["Metadata/NPC/A/RenlyIntro.ot", "Metadata/NPC/A/Renly.ot"]);
        let empty = |_: &str| None;
        catalog.read_details(&empty, &many, &exists, &Schema::empty(), true).unwrap();
        assert_eq!(catalog.npcs[0].object.as_deref(), Some("Metadata/NPC/A/renly.ao"));
        assert!(catalog.details_read);
    }

    #[test]
    fn inscriptions_and_unnamed_npcs_are_placeholders() {
        let npc = |id: &str, name: &str| Npc { id: id.into(), name: name.into(), ..Default::default() };
        assert!(npc("Metadata/NPC/Info/RigwaldGlyph1", "Inscription").is_placeholder());
        assert!(npc("Metadata/NPC/Foo", "").is_placeholder());
        assert!(!npc("Metadata/NPC/Four_Act1/Renly", "Renly").is_placeholder());
        assert_eq!(act_label(0), "No act");
        assert_eq!(act_label(3), "Act 3");
    }

    fn short(path: &str) -> &str {
        path.rsplit('/').next().unwrap_or(path)
    }

    /// Reads the open install's classes and NPCs and prints what it found.
    /// Run with: cargo test --release characters_real_data -- --ignored --nocapture
    #[test]
    #[ignore]
    fn characters_real_data() {
        let (reader, steam, index) = crate::parsers::real_install();
        let fetch = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let schema: Schema = serde_json::from_str(&std::fs::read_to_string(crate::settings::AppSettings::get_app_data_dir().join("schema.min.json")).expect("schema.min.json (run the app once first)")).unwrap();
        let is_poe2 = crate::settings::AppSettings::load().game.is_poe2();
        let mut catalog = Catalog::read(&fetch, &schema, is_poe2).unwrap();
        for p in &catalog.players {
            println!("{:<10} {} life {} mana {} str {} dex {} int {} · {:?} · {:?} · {}", p.name, p.object, p.life, p.mana, p.strength, p.dexterity, p.intelligence, p.start_weapons.iter().map(|w| &w.1).collect::<Vec<_>>(), p.items, p.ascendancies.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "));
        }
        let started = std::time::Instant::now();
        let many = |paths: &[String]| crate::bundles::extract::extract_many(paths, &index, reader.as_ref(), steam.as_ref());
        let exists = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).is_some();
        catalog.read_details(&fetch, &many, &exists, &schema, is_poe2).unwrap();
        let real: Vec<&Npc> = catalog.npcs.iter().filter(|n| !n.is_placeholder()).collect();
        let drawn = real.iter().filter(|n| n.object.is_some()).count();
        println!(
            "{} NPCs, {} named · drawn {} · with lines {} · with talk {} · details in {:.1?}",
            catalog.npcs.len(),
            real.len(),
            drawn,
            real.iter().filter(|n| !n.lines.is_empty()).count(),
            real.iter().filter(|n| n.talk > 0).count(),
            started.elapsed()
        );
        for n in real.iter().step_by((real.len() / 10).max(1)) {
            println!("  {:<30} {:<8} {:?} lines {} {:?}", n.label(), crate::characters::act_label(n.act), n.object, n.lines.len(), n.lines.first().map(|l| &l.text));
        }
        for n in real.iter().filter(|n| n.object.is_none()).step_by(25) {
            println!("  undrawn {:<30} {} meta {} chain {:?}", n.label(), n.id, n.metadata, n.object_chain);
        }
        // Each class assembles with a skeleton and a mesh, holding its start weapons; a spread of NPCs too.
        let mut assembled = 0;
        for p in &catalog.players {
            let carried = crate::ui::animated_object_viewer::Carried { variety: None, items: p.items.clone(), acts: p.acts.clone() };
            let mut loader = |f: &str| fetch(f);
            let model = crate::ui::animated_object_viewer::AnimatedObject::load_carrying(&p.object, Some(&carried), &mut loader);
            let roles: Vec<String> = model.iter().flat_map(|m| m.sources.iter()).filter(|s| s.problem.is_some() || s.role.contains("hand") || s.role.contains("item")).map(|s| format!("{} {} {:?}", s.role, short(&s.path), s.problem)).collect();
            let ok = model.as_ref().is_some_and(|m| m.skeleton.is_some() && m.mesh.is_some());
            assembled += ok as usize;
            println!("  model {:<10} drawn {} actions {} · {:?}", p.name, ok, model.as_ref().map_or(0, |m| m.actions.len()), roles);
        }
        let npcs: Vec<&&Npc> = real.iter().filter(|n| n.object.is_some()).step_by(60).collect();
        let mut npc_drawn = 0;
        for n in &npcs {
            let mut loader = |f: &str| fetch(f);
            let model = crate::ui::animated_object_viewer::AnimatedObject::load_carrying(n.object.as_deref().unwrap(), None, &mut loader);
            npc_drawn += model.as_ref().is_some_and(|m| m.mesh.is_some()) as usize;
        }
        println!("{} of {} classes and {} of {} sampled NPCs assemble", assembled, catalog.players.len(), npc_drawn, npcs.len());
        assert_eq!(assembled, catalog.players.len());
        assert!(npc_drawn * 10 >= npcs.len() * 8, "few sampled NPC models assemble");
        assert!(catalog.players.len() >= 6);
        assert!(catalog.players.iter().all(|p| !p.object.is_empty() && p.life > 0), "classes look misread");
        assert!(catalog.players.iter().filter(|p| !p.items.is_empty()).count() * 2 > catalog.players.len(), "few start weapons hold");
        assert!(drawn * 2 > real.len(), "{} of {} named NPCs found a model", drawn, real.len());
    }
}
