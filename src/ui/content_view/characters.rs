//! The Characters page's place in the content view: reading the tables off the UI thread and drawing the picked
//! class or NPC with the same model view the Monsters page uses.

use super::{extract_bundle_file_sync, find_file_info_by_path, AnimatedSlot, ContentView, GgpkReader};
use crate::ui::character_viewer::Picked;
use eframe::egui;

/// A key for a class's or NPC's model among the path hashes of opened files.
fn character_hash(kind: &str, id: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ("character", kind, id).hash(&mut hasher);
    hasher.finish()
}

impl ContentView {
    /// The Characters page: the list on the left, the picked one's numbers on the right and its model between.
    pub fn show_characters(&mut self, ui: &mut egui::Ui, reader: Option<std::sync::Arc<GgpkReader>>, is_poe2: bool, index: &std::sync::Arc<crate::bundles::index::Index>) {
        let Some(schema) = self.dat_viewer.schema.clone() else {
            ui.label(egui::RichText::new("The table schema is not loaded yet.").weak());
            return;
        };
        if self.characters.needs_reading((std::sync::Arc::as_ptr(index) as usize, is_poe2)) {
            let (tx, rx) = std::sync::mpsc::channel();
            let (index, steam, reader) = (index.clone(), self.steam_loader.clone(), reader.clone());
            std::thread::spawn(move || {
                let fetch = |p: &str| -> Option<Vec<u8>> {
                    let fi = find_file_info_by_path(&index, p)?;
                    extract_bundle_file_sync(fi, &index, reader.as_deref(), steam.as_ref())
                };
                // The tables first, then again once each NPC's model and lines are found.
                let mut catalog = match crate::characters::Catalog::read(&fetch, &schema, is_poe2) {
                    Ok(catalog) => catalog,
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                };
                if tx.send(Ok(catalog.clone())).is_err() {
                    return;
                }
                let many = |paths: &[String]| crate::bundles::extract::extract_many(paths, &index, reader.as_deref(), steam.as_ref());
                let exists = |p: &str| find_file_info_by_path(&index, p).is_some();
                if let Err(e) = catalog.read_details(&fetch, &many, &exists, &schema, is_poe2) {
                    catalog.details_problem = Some(e);
                }
                let _ = tx.send(Ok(catalog));
            });
            self.characters.start(rx);
        }
        self.characters.poll(ui.ctx());
        // `show` is not drawn while this page is, so the model's textures are taken in here.
        self.mesh_textures.poll(ui.ctx(), |_, material| std::sync::Arc::new(material));
        match self.characters.catalog() {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(egui::RichText::new("Reading the character tables").weak());
                });
                return;
            }
            Some(Err(e)) => {
                ui.label(egui::RichText::new(e.clone()).color(egui::Color32::from_rgb(220, 120, 110)));
                return;
            }
            Some(Ok(_)) => {}
        }
        self.characters.list(ui);
        let actions = self.characters.details(ui);
        // What to draw: the object, the key it is kept under, and what it holds and plays.
        let wanted = self.characters.picked().map(|picked| {
            let object = picked.object().map(str::to_string);
            match picked {
                Picked::Player(p) => (object, character_hash("player", &p.id), crate::ui::animated_object_viewer::Carried { variety: None, items: p.items.clone(), acts: p.acts.clone() }),
                // NPCs drawn with one model share it, whichever row of theirs is picked.
                Picked::Npc(n) => (object.clone(), character_hash("npc", object.as_deref().unwrap_or(&n.id)), crate::ui::animated_object_viewer::Carried::default()),
            }
        });
        let opened = match wanted {
            None => {
                let ask = match self.characters.tab {
                    crate::ui::character_viewer::Tab::Players => "Pick a class from the list",
                    crate::ui::character_viewer::Tab::Npcs => "Pick an NPC from the list",
                };
                ui.centered_and_justified(|ui| ui.label(egui::RichText::new(ask).weak()));
                None
            }
            Some((None, _, _)) => {
                ui.centered_and_justified(|ui| ui.label(egui::RichText::new("No model is known for this one").weak()));
                None
            }
            Some((Some(object), hash, carried)) => self.show_character_model(ui, &object, hash, carried, reader.clone(), index),
        };
        if let Some((table, row)) = actions.open_row {
            let found = crate::dat::relational::DAT_DIRS
                .iter()
                .find_map(|dir| find_file_info_by_path(index, &format!("{}{}{}", dir, table.to_ascii_lowercase(), crate::dat::relational::DAT_EXT)));
            match found {
                Some(fi) => {
                    self.dat_viewer.pending_scroll_row = Some(row as u32);
                    self.selection_requested = Some(crate::ui::app::FileSelection::BundleFile(fi.path_hash));
                }
                None => self.last_error = Some(format!("{} is not in the index", table)),
            }
        }
        if let Some(path) = actions.open.or(opened) {
            self.open_path(index, &path);
        }
    }

    /// The object, assembled off the UI thread once, holding and playing what `carried` gives, using the environment shared by both character tabs.
    fn show_character_model(&mut self, ui: &mut egui::Ui, object: &str, hash: u64, carried: crate::ui::animated_object_viewer::Carried, reader: Option<std::sync::Arc<GgpkReader>>, index: &std::sync::Arc<crate::bundles::index::Index>) -> Option<String> {
        if !self.animated_objects.iter().any(|(h, _)| *h == hash) {
            let (tx, rx) = std::sync::mpsc::channel();
            let (index, steam, reader, object) = (index.clone(), self.steam_loader.clone(), reader.clone(), object.to_string());
            std::thread::spawn(move || {
                let mut loader = |p: &str| -> Option<Vec<u8>> {
                    let fi = find_file_info_by_path(&index, p)?;
                    extract_bundle_file_sync(fi, &index, reader.as_deref(), steam.as_ref())
                };
                let _ = tx.send(crate::ui::animated_object_viewer::AnimatedObject::load_carrying(&object, Some(&carried), &mut loader).map(std::sync::Arc::new));
            });
            self.keep_animated_object(hash, AnimatedSlot::Loading(rx));
        }
        match self.animated_object(ui.ctx(), hash) {
            (true, _) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(egui::RichText::new("Assembling the model").weak());
                });
                None
            }
            (false, None) => {
                ui.centered_and_justified(|ui| ui.label(egui::RichText::new(format!("{} names no skeleton or mesh", object)).weak()));
                None
            }
            (false, Some(model)) => {
                let automatic = match self.monsters.catalog() {
                    Some(Ok(c)) => c.common_light.as_ref().map(|s| s.environment.clone()),
                    _ => None,
                };
                let mut apply = false;
                egui::Panel::top("character_environment").show(ui, |ui| {
                    apply = self.character_env.show(ui, index, automatic.as_deref());
                });
                let env = self.character_env.path(automatic.as_deref()).map(str::to_owned);
                let lighting = env.as_deref()
                    .and_then(|path| self.area_lighting(ui.ctx(), path, reader.clone(), index))
                    .filter(|light| super::environments::usable(light))
                    .map(|light| self.character_env.inspector.inspect(ui, light));
                let anim = self.animation_state.entry(hash).or_default();
                let state = self.mesh_view_state.entry(hash).or_default();
                if let Some(path) = env.as_deref() {
                    if apply {
                        state.lit = true;
                        state.env = true;
                    }
                    if let Some(slot) = self.area_lights.peek(path) {
                        super::environments::status(ui, slot, state);
                    }
                }
                let mut wanted = Vec::new();
                let opened = crate::ui::animated_object_viewer::AnimatedObjectViewer::show_lit(ui, hash, &model, anim, state, &self.mesh_textures.cache, &mut wanted, lighting.as_ref());
                self.ensure_mesh_textures(reader, index, wanted);
                opened
            }
        }
    }
}
