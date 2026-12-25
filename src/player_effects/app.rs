//! The window: classes and their skills on the left, the body playing the chosen skill in the middle.

use crate::actions::{Action, Actions};
use crate::catalog::{Catalog, Class, Item, Skill};
use crate::projectile::Projectile;
use crate::scene::Scene;
use crate::ui::animated_object_viewer::{AnimatedObjectViewer, AnimationState};
use crate::ui::mesh_preview::{Material, Materials, MeshPreviewState};
use eframe::egui::{self, RichText};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// The game files, opened the way the explorer's settings say.
struct Source {
    index: crate::bundles::index::Index,
    ggpk: Option<crate::ggpk::reader::GgpkReader>,
    steam: Option<crate::bundles::steam::SteamBundleLoader>,
}

impl Source {
    fn open(settings: &crate::settings::AppSettings) -> Result<Self, String> {
        if let Some(path) = settings.ggpk_path.as_ref().filter(|p| !p.is_empty()) {
            let ggpk = crate::ggpk::reader::GgpkReader::open(path).map_err(|e| format!("{}: {}", path, e))?;
            let cache = crate::settings::AppSettings::get_app_data_dir().join(crate::settings::INDEX_CACHE_FILENAME);
            let index = match crate::bundles::index::Index::load_from_cache(&cache) {
                Ok(index) => index,
                Err(_) => {
                    let record = ggpk.read_file_by_path("Bundles2/_.index.bin").map_err(|e| e.to_string())?.ok_or("the GGPK has no bundle index")?;
                    let mut index = crate::cli::read_index_bundle(ggpk.get_data_slice(record.data_offset, record.data_length).map_err(|e| e.to_string())?)?;
                    index.add_ggpk_streamed_textures(&ggpk);
                    index
                }
            };
            return Ok(Self { index, ggpk: Some(ggpk), steam: None });
        }
        let dir = settings.steam_path.as_ref().filter(|p| !p.is_empty()).ok_or("the explorer's settings name neither a GGPK nor a Steam install: open one in GGPK Explorer first")?;
        let steam = crate::bundles::steam::SteamBundleLoader::new(dir.into());
        let bytes = steam.load_index_bytes().map_err(|e| format!("{}: {}", dir, e))?;
        let mut cursor = std::io::Cursor::new(&bytes);
        let bundle = crate::bundles::bundle::Bundle::read_header(&mut cursor).map_err(|e| e.to_string())?;
        let mut index = crate::bundles::index::Index::read(&bundle.decompress(&mut cursor).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        steam.add_loose_files_to_index(&mut index);
        steam.add_streamed_textures_to_index(&mut index);
        Ok(Self { index, ggpk: None, steam: Some(steam) })
    }

    fn fetch(&self, path: &str) -> Option<Vec<u8>> {
        let info = crate::bundles::extract::find_file_info_by_path(&self.index, path)?;
        crate::bundles::extract::extract_bundle_file_sync(info, &self.index, self.ggpk.as_ref(), self.steam.as_ref())
    }
}

/// What the start-up thread reads.
struct Opened {
    source: Arc<Source>,
    catalog: Catalog,
}

fn open() -> Result<Opened, String> {
    let settings = crate::settings::AppSettings::load();
    let source = Arc::new(Source::open(&settings)?);
    let schema_path = crate::settings::AppSettings::get_app_data_dir().join("schema.min.json");
    let text = std::fs::read_to_string(&schema_path).map_err(|_| format!("{} is missing: run GGPK Explorer once to fetch it", schema_path.display()))?;
    let schema: crate::dat::schema::Schema = serde_json::from_str(&text).map_err(|e| format!("{}: {}", schema_path.display(), e))?;
    let fetch = |p: &str| source.fetch(p);
    let catalog = Catalog::read(&fetch, &schema, settings.game.is_poe2());
    Ok(Opened { source, catalog })
}

/// One skill as the list shows it: every granted effect with the same name and action is one entry.
#[derive(Clone)]
struct Entry {
    name: String,
    animation: String,
    /// The granted effects, by id, it stands for.
    ids: Vec<String>,
}

fn entries(skills: &[Skill], actions: &Actions) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for skill in skills {
        let Some(animation) = skill.animation.as_deref().filter(|a| actions.has(a)) else { continue };
        let name = if skill.name.is_empty() { skill.active.clone() } else { skill.name.clone() };
        match out.iter_mut().find(|e| e.name == name && e.animation == animation) {
            Some(entry) => entry.ids.push(skill.id.clone()),
            None => out.push(Entry { name, animation: animation.to_string(), ids: vec![skill.id.clone()] }),
        }
    }
    out.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()).then_with(|| a.animation.cmp(&b.animation)));
    out
}

/// The stances an action plays in, as the steps that have a timeline name them, the object's own first.
fn stances(actions: &[Action]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for action in actions.iter().filter(|a| a.timeline.is_some() && !a.clips.is_empty()) {
        let label = action.stance_label();
        if !out.contains(&label) {
            out.push(label);
        }
    }
    out
}

/// The colour of skills, stances and clips that play effects.
const EFFECTS: egui::Color32 = egui::Color32::from_rgb(255, 150, 60);

/// What the effect scan of one class sends: an action, and the stances it plays effects in.
type Found = (String, Vec<String>);

enum State {
    Opening(Receiver<Result<Opened, String>>),
    Failed(String),
    Ready(Box<Ready>),
}

struct Ready {
    source: Arc<Source>,
    catalog: Catalog,
    class: usize,
    actions: Arc<Actions>,
    entries: Vec<Entry>,
    filter: String,
    /// Whether skills marked `[DNT…]` are listed.
    unused: bool,
    /// Whether only skills that play effects are listed.
    only_effects: bool,
    skill: Option<usize>,
    /// The chosen skill's steps in every stance, and the stance shown.
    resolved: Vec<Action>,
    stance: usize,
    scene: Option<Arc<Scene>>,
    loading: Option<Receiver<Scene>>,
    anim: AnimationState,
    preview: MeshPreviewState,
    /// A clip to play once the viewer has made its own first pick.
    pending_clip: Option<usize>,
    materials: Materials,
    asked: HashSet<String>,
    textures: Option<Receiver<Vec<(String, Option<Material>)>>>,
    /// The stances each action, by name, plays effects in, as far as the scan has come.
    effects: HashMap<String, Vec<String>>,
    /// The item chosen for each item stance, by id.
    chosen: HashMap<String, String>,
    /// The projectile chosen for each skill, by its entry's name and action: `None` for none.
    fired: HashMap<(String, String), Option<String>>,
    scan: Option<Receiver<Found>>,
    /// Timelines the scans have read, kept for the next class's.
    timelines: Arc<std::sync::Mutex<crate::marks::Timelines>>,
}

impl Ready {
    fn new(opened: Opened) -> Self {
        let class = opened.catalog.classes.iter().position(|c| c.name == "Sorceress").unwrap_or(0);
        let mut ready = Self {
            source: opened.source,
            catalog: opened.catalog,
            class,
            actions: Arc::new(Actions::default()),
            entries: Vec::new(),
            filter: String::new(),
            unused: false,
            only_effects: false,
            skill: None,
            resolved: Vec::new(),
            stance: 0,
            scene: None,
            loading: None,
            anim: AnimationState::default(),
            preview: MeshPreviewState::default(),
            pending_clip: None,
            materials: Materials::new(),
            asked: HashSet::new(),
            textures: None,
            effects: HashMap::new(),
            chosen: HashMap::new(),
            fired: HashMap::new(),
            scan: None,
            timelines: Arc::default(),
        };
        ready.pick_class(class);
        ready
    }

    fn class(&self) -> Option<&Class> {
        self.catalog.classes.get(self.class)
    }

    fn pick_class(&mut self, class: usize) {
        self.class = class;
        let Some(c) = self.catalog.classes.get(class) else { return };
        let source = self.source.clone();
        let mut loader = |p: &str| source.fetch(p);
        self.actions = Arc::new(Actions::read(&c.actions, &mut loader));
        let keep = self.skill.and_then(|s| self.entries.get(s)).map(|e| (e.name.clone(), e.animation.clone()));
        self.entries = entries(&self.catalog.skills, &self.actions);
        self.scan_effects();
        self.skill = keep.and_then(|(n, a)| self.entries.iter().position(|e| e.name == n && e.animation == a));
        match self.skill {
            Some(s) => self.pick_skill(s),
            None => {
                self.resolved.clear();
                self.scene = None;
            }
        }
    }

    fn pick_skill(&mut self, skill: usize) {
        self.skill = Some(skill);
        let Some(entry) = self.entries.get(skill) else { return };
        let before = stances(&self.resolved).get(self.stance).cloned();
        self.resolved = self.actions.resolve(&entry.animation);
        let now = stances(&self.resolved);
        // The stance kept from the skill before, else one that holds what the class starts with, else the first.
        let starts: Vec<&str> = self.class().map(|c| self.catalog.items.iter().filter(|i| c.start_weapons.iter().any(|w| w.eq_ignore_ascii_case(&i.id))).map(|i| i.stance.as_str()).collect()).unwrap_or_default();
        let holds_start = now.iter().position(|label| {
            let Some(step) = self.resolved.iter().find(|a| a.stance_label() == *label) else { return false };
            let hands = crate::weapons::hands(&step.stance, &self.catalog.stances);
            !hands.is_empty() && hands.iter().all(|h| starts.contains(&h.stance.as_str()))
        });
        self.stance = before.and_then(|b| now.iter().position(|s| *s == b)).or(holds_start).unwrap_or(0);
        self.load();
    }

    /// Finds on another thread, from the timelines alone, which of the class's actions play effects, and in which stances.
    fn scan_effects(&mut self) {
        self.effects.clear();
        let mut names: Vec<String> = self.entries.iter().map(|e| e.animation.clone()).collect();
        names.sort();
        names.dedup();
        let (actions, source, timelines) = (self.actions.clone(), self.source.clone(), self.timelines.clone());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut loader = |p: &str| source.fetch(p);
            for name in names {
                let found = {
                    let mut timelines = timelines.lock().unwrap_or_else(|e| e.into_inner());
                    crate::marks::stances_with_effects(&actions, &name, &mut timelines, &mut loader)
                };
                // A class picked since has dropped the receiver.
                if tx.send((name, found)).is_err() {
                    return;
                }
            }
        });
        self.scan = Some(rx);
    }

    /// Whether action `name` plays effects: `None` while the scan has not come to it.
    fn has_effects(&self, name: &str) -> Option<bool> {
        self.effects.get(name).map(|s| !s.is_empty())
    }

    /// The hands the chosen stance holds something in.
    fn hands(&self) -> Vec<crate::weapons::Hand> {
        let label = stances(&self.resolved).get(self.stance).cloned();
        let Some(step) = self.resolved.iter().find(|a| Some(a.stance_label()) == label) else { return Vec::new() };
        crate::weapons::hands(&step.stance, &self.catalog.stances)
    }

    /// The item held in item stance `stance`: the one chosen for it, else the class's own pick.
    fn held(&self, stance: &str) -> Option<&Item> {
        let chosen = self.chosen.get(stance).and_then(|id| self.catalog.items.iter().find(|i| i.id == *id && i.stance == stance));
        chosen.or_else(|| crate::weapons::pick(&self.catalog.items, stance, self.class()?))
    }

    /// The projectiles named as the chosen skill is, the likeliest first.
    fn projectiles(&self) -> Vec<&Projectile> {
        let Some(entry) = self.skill.and_then(|s| self.entries.get(s)) else { return Vec::new() };
        let skills = self.catalog.skills.iter().filter(|s| entry.ids.contains(&s.id) && s.animation.as_deref() == Some(entry.animation.as_str()));
        let names: Vec<&str> = skills.flat_map(|s| [s.id.as_str(), s.active.as_str()]).chain([entry.name.as_str(), entry.animation.as_str()]).collect();
        crate::projectile::candidates(&self.catalog.projectiles, &names)
    }

    /// The projectile the chosen skill fires: the one chosen for it, else the likeliest.
    fn fired(&self) -> Option<&Projectile> {
        let entry = self.skill.and_then(|s| self.entries.get(s))?;
        let candidates = self.projectiles();
        match self.fired.get(&(entry.name.clone(), entry.animation.clone())) {
            Some(None) => None,
            Some(Some(id)) => candidates.into_iter().find(|p| p.id == *id),
            None => candidates.into_iter().next(),
        }
    }

    /// Puts the scene together on its own thread, for the chosen stance alone.
    fn load(&mut self) {
        let (Some(class), Some(entry)) = (self.class().cloned(), self.skill.and_then(|s| self.entries.get(s)).cloned()) else { return };
        let stance = stances(&self.resolved).get(self.stance).cloned();
        let actions: Vec<Action> = self.resolved.iter().filter(|a| Some(a.stance_label()) == stance).cloned().collect();
        let held: Vec<(&'static str, String, String)> = self.hands().into_iter().filter_map(|h| self.held(&h.stance).map(|i| (h.role, h.socket.to_string(), i.object.clone()))).collect();
        let fired = self.fired().cloned();
        let source = self.source.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut loader = |p: &str| source.fetch(p);
            let _ = tx.send(Scene::load(&class, &entry.animation, actions, held, fired.as_ref(), &mut loader));
        });
        self.loading = Some(rx);
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(scene) = self.loading.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.loading = None;
            self.pending_clip = scene.played.first().map(|p| p.clip);
            self.scene = Some(Arc::new(scene));
            self.anim = AnimationState::default();
            self.preview = MeshPreviewState::default();
        }
        if let Some(batch) = self.textures.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.textures = None;
            for (name, material) in batch {
                self.materials.insert(name, material.map(Arc::new));
            }
        }
        if let Some(rx) = &self.scan {
            loop {
                match rx.try_recv() {
                    Ok((name, stances)) => {
                        self.effects.insert(name, stances);
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.scan = None;
                        break;
                    }
                }
            }
        }
        if self.loading.is_some() || self.textures.is_some() || self.scan.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    /// Decodes on another thread the textures the viewer asked for and does not have.
    fn fetch_textures(&mut self, wanted: Vec<String>) {
        if self.textures.is_some() {
            return;
        }
        let missing: Vec<String> = wanted.into_iter().filter(|w| !self.materials.contains_key(w) && !self.asked.contains(w)).collect::<HashSet<_>>().into_iter().collect();
        if missing.is_empty() {
            return;
        }
        self.asked.extend(missing.iter().cloned());
        let source = self.source.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::ui::content_view::fetch_mesh_textures(source.ggpk.as_ref(), &source.index, source.steam.as_ref(), &Default::default(), missing));
        });
        self.textures = Some(rx);
    }

    fn side(&mut self, ui: &mut egui::Ui) {
        ui.heading("Class");
        let names: Vec<String> = self.catalog.classes.iter().map(|c| c.name.clone()).collect();
        let mut class = self.class;
        egui::ComboBox::from_id_salt("class").width(ui.available_width()).selected_text(names.get(class).cloned().unwrap_or_default()).show_ui(ui, |ui| {
            for (i, name) in names.iter().enumerate() {
                ui.selectable_value(&mut class, i, name);
            }
        });
        if class != self.class {
            self.pick_class(class);
        }
        if let Some(c) = self.class() {
            ui.label(RichText::new(&c.object).small().weak());
            ui.label(RichText::new(&c.actions).small().weak());
        }
        for problem in &self.catalog.problems {
            ui.colored_label(ui.visuals().warn_fg_color, problem);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.heading("Skill");
            ui.label(RichText::new(format!("{} with an action", self.entries.len())).weak());
        });
        let with = self.entries.iter().filter(|e| self.has_effects(&e.animation) == Some(true)).count();
        ui.horizontal(|ui| {
            ui.label(RichText::new("■ plays effects").color(EFFECTS)).on_hover_text("Its timeline puts particles, trails, effect packs or objects on the body in at least one stance");
            ui.label(RichText::new(format!("{}", with)).weak());
            if self.scan.is_some() {
                ui.spinner();
                let names: HashSet<&str> = self.entries.iter().map(|e| e.animation.as_str()).collect();
                ui.label(RichText::new(format!("reading timelines {}/{}", self.effects.len(), names.len())).weak());
            }
        });
        ui.checkbox(&mut self.only_effects, "Only skills that play effects");
        ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Filter by name or action").desired_width(f32::INFINITY));
        ui.checkbox(&mut self.unused, "Show skills marked [DNT]").on_hover_text("Skills the game's own names mark as not in use");
        let filter = self.filter.to_ascii_lowercase();
        let shown: Vec<usize> = (0..self.entries.len())
            .filter(|&i| self.unused || !self.entries[i].name.starts_with("[DNT"))
            .filter(|&i| !self.only_effects || self.has_effects(&self.entries[i].animation) == Some(true))
            .filter(|&i| filter.is_empty() || self.entries[i].name.to_ascii_lowercase().contains(&filter) || self.entries[i].animation.to_ascii_lowercase().contains(&filter))
            .collect();
        let mut picked = None;
        let row = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row, shown.len(), |ui, range| {
            // One line to a row, as the rows are counted.
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            for &i in &shown[range] {
                let entry = &self.entries[i];
                let text = if entry.name.eq_ignore_ascii_case(&entry.animation) { entry.name.clone() } else { format!("{}  ·  {}", entry.name, entry.animation) };
                let text = match self.has_effects(&entry.animation) {
                    Some(true) => RichText::new(text).color(EFFECTS),
                    Some(false) => RichText::new(text),
                    None => RichText::new(text).weak(),
                };
                let response = ui.selectable_label(self.skill == Some(i), text).on_hover_text(entry.ids.join("\n"));
                if response.clicked() {
                    picked = Some(i);
                }
            }
        });
        if let Some(i) = picked.filter(|i| Some(*i) != self.skill) {
            self.pick_skill(i);
        }
    }

    fn top(&mut self, ui: &mut egui::Ui) {
        let Some(entry) = self.skill.and_then(|s| self.entries.get(s)).cloned() else {
            ui.label(RichText::new("Pick a skill on the left.").weak());
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&entry.name).strong());
            ui.label(RichText::new(format!("action {}", entry.animation)).weak());
            let names = stances(&self.resolved);
            let mut stance = self.stance;
            ui.label("Stance");
            let lit: Vec<String> = self.effects.get(&entry.animation).cloned().unwrap_or_default();
            let paint = |name: &str| if lit.iter().any(|l| l == name) { RichText::new(name).color(EFFECTS) } else { RichText::new(name) };
            let shown = names.get(stance).map(|n| paint(n)).unwrap_or_else(|| RichText::new("none plays"));
            egui::ComboBox::from_id_salt("stance").selected_text(shown).height(480.0).show_ui(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    ui.selectable_value(&mut stance, i, paint(name));
                }
            });
            if stance != self.stance {
                self.stance = stance;
                self.load();
            }
            // What each hand holds, and the other items held the same way.
            let mut reload = false;
            for hand in self.hands() {
                let choices: Vec<(String, String)> = crate::weapons::choices(&self.catalog.items, &hand.stance).into_iter().map(|i| (i.id.clone(), if i.name.is_empty() { i.id.clone() } else { i.name.clone() })).collect();
                let current = self.held(&hand.stance).map(|i| i.id.clone());
                let mut picked = current.clone();
                ui.label(format!("{}", hand.role));
                let shown = choices.iter().find(|(id, _)| Some(id) == current.as_ref()).map(|(_, n)| n.clone()).unwrap_or_else(|| "nothing".to_string());
                egui::ComboBox::from_id_salt(("held", hand.role)).selected_text(shown).height(480.0).show_ui(ui, |ui| {
                    for (id, name) in &choices {
                        ui.selectable_value(&mut picked, Some(id.clone()), name).on_hover_text(id);
                    }
                }).response.on_hover_text(format!("held as {}", hand.stance));
                if picked != current {
                    if let Some(id) = picked {
                        self.chosen.insert(hand.stance.clone(), id);
                        reload = true;
                    }
                }
            }
            // The projectile, a guess from its name, as no table says which a player's skill fires.
            let candidates: Vec<(String, String)> = self.projectiles().into_iter().map(|p| (p.id.clone(), p.id.rsplit('/').next().unwrap_or(&p.id).to_string())).collect();
            if !candidates.is_empty() {
                let current = self.fired().map(|p| p.id.clone());
                let mut picked = current.clone();
                ui.label("Projectile");
                let shown = candidates.iter().find(|(id, _)| Some(id) == current.as_ref()).map(|(_, n)| n.clone()).unwrap_or_else(|| "none".to_string());
                egui::ComboBox::from_id_salt("projectile").selected_text(shown).show_ui(ui, |ui| {
                    ui.selectable_value(&mut picked, None, "none");
                    for (id, name) in &candidates {
                        ui.selectable_value(&mut picked, Some(id.clone()), name).on_hover_text(id);
                    }
                }).response.on_hover_text("A guess: the projectile whose name is the skill's. No table says which projectile a player's skill fires.");
                if picked != current {
                    self.fired.insert((entry.name.clone(), entry.animation.clone()), picked);
                    reload = true;
                }
            }
            if reload {
                self.load();
            }
            if self.loading.is_some() {
                ui.spinner();
            }
        });
        let Some(scene) = self.scene.clone() else { return };
        // A held item that could not be put in the hand.
        for source in scene.object.iter().flat_map(|o| o.sources.iter()).filter(|s| matches!(s.role, "main hand" | "off hand")) {
            if let Some(problem) = &source.problem {
                ui.colored_label(ui.visuals().warn_fg_color, format!("{} {}: {}", source.role, source.path, problem));
            }
        }
        if let Some(problem) = &scene.problem {
            ui.colored_label(ui.visuals().warn_fg_color, problem);
        }
        if let Some(flight) = scene.flights.first() {
            let guessed = scene.flights.iter().filter(|f| f.guessed).count();
            let mut text = format!("projectile flies {:.0} units in {:.2} s from the clip's contact", (0..3).map(|i| (flight.to[i] - flight.from[i]).powi(2)).sum::<f32>().sqrt(), flight.seconds);
            if guessed > 0 {
                text.push_str(&format!("; {} of {} clips name no contact, so they let it go at {:.1} s", guessed, scene.flights.len(), flight.start));
            }
            ui.label(RichText::new(text).weak()).on_hover_text("Its effects and its own model, if it has one, fly straight ahead; the model shows only in flight");
        }
        let Some(skeleton) = scene.object.as_ref().and_then(|o| o.skeleton.as_ref()) else { return };
        // The clips the scene drew some effect in.
        let lit: HashSet<String> = scene.object.as_ref().and_then(|o| o.effects.as_ref()).map(|e| {
            e.notes.iter().filter(|n| n.drawn > 0).filter_map(|n| match &n.when {
                crate::ui::effects::When::During { clip, .. } => Some(clip.clone()),
                crate::ui::effects::When::Always => None,
            }).collect()
        }).unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.label("Clips");
            for played in &scene.played {
                let Some(clip) = skeleton.clips.get(played.clip) else { continue };
                let step = &scene.actions[played.action];
                let mut hover = format!("{}\nstep {}", step.timeline.as_deref().unwrap_or(""), step.step + 1);
                if let Some(variant) = &step.variant {
                    hover.push_str(&format!(", variant {}", variant));
                }
                let text = if lit.contains(&clip.name.to_ascii_lowercase()) { RichText::new(&clip.name).color(EFFECTS) } else { RichText::new(&clip.name) };
                if ui.selectable_label(self.anim.clip == Some(played.clip), text).on_hover_text(hover).clicked() {
                    self.anim.clip = Some(played.clip);
                    self.anim.time = 0.0;
                }
            }
        });
        let unread: Vec<&Action> = scene.actions.iter().filter(|a| a.problem.is_some()).collect();
        if !unread.is_empty() {
            ui.collapsing(format!("{} steps could not be read", unread.len()), |ui| {
                for a in unread {
                    ui.label(format!("{}: {}", a.stance_label(), a.problem.as_deref().unwrap_or("")));
                }
            });
        }
    }

    fn view(&mut self, ui: &mut egui::Ui) {
        let Some(scene) = self.scene.clone() else {
            if self.loading.is_some() {
                ui.centered_and_justified(|ui| ui.spinner());
            }
            return;
        };
        let Some(object) = scene.object.as_ref() else { return };
        let mut wanted = Vec::new();
        let id = 0x5045_5f53_4345_4e45_u64;
        let opened = AnimatedObjectViewer::show(ui, id, object, &mut self.anim, &mut self.preview, &self.materials, &mut wanted);
        // The viewer picks an idle the first time it shows an object; the action's first clip goes over it.
        if let Some(clip) = self.pending_clip.take() {
            self.anim.clip = Some(clip);
            self.anim.time = 0.0;
        }
        if let Some(path) = opened {
            ui.ctx().copy_text(path);
        }
        self.fetch_textures(wanted);
    }
}

struct PlayerEffects {
    state: State,
}

impl eframe::App for PlayerEffects {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let State::Opening(rx) = &self.state {
            match rx.try_recv() {
                Ok(Ok(opened)) => self.state = State::Ready(Box::new(Ready::new(opened))),
                Ok(Err(e)) => self.state = State::Failed(e),
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        match &mut self.state {
            State::Opening(_) => {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.centered_and_justified(|ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Opening the game files and reading the class and skill tables");
                        });
                    });
                });
            }
            State::Failed(e) => {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.colored_label(ui.visuals().error_fg_color, e.as_str());
                });
            }
            State::Ready(ready) => {
                ready.poll(&ctx);
                egui::Panel::left("classes_and_skills").resizable(true).default_size(300.0).show(ui, |ui| ready.side(ui));
                egui::Panel::top("skill_bar").show(ui, |ui| ready.top(ui));
                egui::CentralPanel::default().show(ui, |ui| ready.view(ui));
            }
        }
    }
}

pub fn run() -> eframe::Result<()> {
    // Effects are drawn by their own materials, compiled from the game's shader graphs, unless asked not to.
    let compiled = std::env::var_os("PE_NO_GRAPHS").is_none();
    crate::ui::effects::graph::ENABLED.store(compiled, std::sync::atomic::Ordering::Relaxed);
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default().with_inner_size([1440.0, 900.0]).with_min_inner_size([800.0, 520.0]).with_title("PoE 2 Player Effects"),
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(eframe::egui_wgpu::WgpuSetupCreateNew {
                device_descriptor: Arc::new(|adapter| eframe::wgpu::DeviceDescriptor {
                    label: Some("player effects device"),
                    required_features: crate::render::device_features(adapter),
                    required_limits: crate::render::device_limits(adapter),
                    ..Default::default()
                }),
                ..eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle()
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native(
        "PoE 2 Player Effects",
        options,
        Box::new(|cc| {
            if let Some(state) = cc.wgpu_render_state.as_ref() {
                crate::ui::mesh_preview::install_wgpu(state, &cc.egui_ctx);
            }
            egui_extras::install_image_loaders(&cc.egui_ctx);
            let (tx, rx) = channel();
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(open());
                ctx.request_repaint();
            });
            Ok(Box::new(PlayerEffects { state: State::Opening(rx) }))
        }),
    )
}
