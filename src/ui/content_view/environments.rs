//! Shared environment selection for player classes and NPCs.
use super::LightingSlot;
use crate::bundles::index::Index;
use crate::ui::mesh_preview::{MeshPreview, MeshPreviewState};
use egui::{Button, Popup, PopupCloseBehavior, Ui};
use std::sync::{mpsc, Arc};

#[derive(Default)]
enum Selection {
    #[default]
    Auto,
    Studio,
    File(String),
}

#[derive(Default)]
pub(super) struct Picker {
    selection: Selection,
    paths: Vec<String>,
    pending: Option<mpsc::Receiver<Vec<String>>>,
    started: bool,
    query: String,
    pub(super) inspector: crate::ui::mesh_preview::lighting::Inspector,
}

fn catalog<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut result: Vec<_> = paths
        .filter(|p| {
            p.as_bytes()
                .last_chunk::<4>()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(b".env"))
        })
        .map(|p| crate::ui::links::normalize(p).to_ascii_lowercase())
        .collect();
    result.sort_unstable();
    result.dedup();
    result.sort_by(|a, b| name(a).cmp(name(b)));
    result
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn matching<'a>(paths: &'a [String], query: &str) -> Vec<&'a str> {
    let query = query.to_ascii_lowercase().replace('\\', "/");
    let words: Vec<_> = query.split_whitespace().collect();
    paths
        .iter()
        .map(String::as_str)
        .filter(|p| words.iter().all(|word| p.contains(word)))
        .collect()
}

impl Picker {
    pub(super) fn path<'a>(&'a self, automatic: Option<&'a str>) -> Option<&'a str> {
        match &self.selection {
            Selection::Auto => automatic,
            Selection::Studio => None,
            Selection::File(path) => Some(path),
        }
    }

    fn poll(&mut self, ui: &Ui, index: &Arc<Index>) {
        if !self.started {
            self.started = true;
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            let index = Arc::clone(index);
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let paths = catalog(index.files.values().map(|file| file.path.as_str()));
                let _ = tx.send(paths);
                ctx.request_repaint();
            });
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(paths) => self.paths = paths,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => self.started = false,
            }
            self.pending = None;
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        index: &Arc<Index>,
        automatic: Option<&str>,
    ) -> bool {
        self.poll(ui, index);
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Environment");
            if ui
                .selectable_label(matches!(self.selection, Selection::Auto), "Auto")
                .on_hover_text(
                    "Use the common monster area when available, otherwise studio lighting",
                )
                .clicked()
            {
                self.selection = Selection::Auto;
                apply = true;
            }
            if ui
                .selectable_label(matches!(self.selection, Selection::Studio), "Studio")
                .clicked()
            {
                self.selection = Selection::Studio;
            }
            let current = self.path(automatic);
            let button = ui
                .add_sized(
                    [ui.available_width().clamp(110.0, 310.0), 24.0],
                    Button::new(format!("{}  ▾", current.map(name).unwrap_or("Choose .env")))
                        .truncate(),
                )
                .on_hover_text(current.unwrap_or("Search all environment files"));
            let width = (ui.ctx().viewport_rect().width() - 32.0).clamp(180.0, 520.0);
            Popup::from_toggle_button_response(&button)
                .width(width)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    let text = ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .hint_text("Search by file name or folder")
                            .desired_width(f32::INFINITY),
                    );
                    if button.clicked() {
                        text.request_focus();
                    }
                    if self.pending.is_some() {
                        ui.spinner();
                        ui.label("Finding environments...");
                        return;
                    }
                    let rows = matching(&self.paths, &self.query);
                    ui.weak(format!(
                        "{} of {} environments",
                        rows.len(),
                        self.paths.len()
                    ));
                    let mut scroll = egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .auto_shrink([false, true]);
                    if text.changed() {
                        scroll = scroll.vertical_scroll_offset(0.0);
                    }
                    scroll.show_rows(ui, 26.0, rows.len(), |ui, range| {
                        for i in range {
                            let path = rows[i];
                            let selected =
                                matches!(&self.selection, Selection::File(p) if p == path);
                            let folder = path.rsplit_once('/').map_or("", |(dir, _)| dir);
                            let label = format!("{}    {}", name(path), folder);
                            if ui
                                .add_sized(
                                    [ui.available_width(), 26.0],
                                    Button::selectable(selected, label).truncate(),
                                )
                                .on_hover_text(path)
                                .clicked()
                            {
                                self.selection = Selection::File(path.to_owned());
                                apply = true;
                                ui.close();
                            }
                        }
                    });
                });
        });
        apply
    }
}

pub(super) fn usable(light: &crate::ui::mesh_preview::lighting::Lighting) -> bool {
    light
        .env
        .light
        .iter()
        .chain(&light.env.player_light)
        .any(|&v| v > 0.0)
        || (light.diffuse.is_some() && light.specular.is_some())
}

pub(super) fn status(ui: &mut Ui, slot: &LightingSlot, state: &mut MeshPreviewState) {
    match slot {
        LightingSlot::Loading(_) => {
            ui.weak("Loading environment...");
        }
        LightingSlot::Ready(None) => {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Could not read this environment. Using studio lighting.",
            );
        }
        LightingSlot::Ready(Some(light)) => {
            if !usable(light) {
                ui.weak("No usable lighting in this environment. Using studio lighting.");
            } else if !MeshPreview::draws_on_card(ui.ctx(), state) || !state.z_up {
                ui.weak("Environment lighting requires GPU and -Z up.");
            } else if !state.lit || !state.env {
                if ui.button("Enable Lit and Env").clicked() {
                    state.lit = true;
                    state.env = true;
                }
            } else if light.diffuse.is_none() || light.specular.is_none() {
                ui.weak("Direct light only. Environment cube maps unavailable.");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_preserves_same_names_in_distinct_folders() {
        let paths = catalog(
            [
                "Z/B.env",
                "A/B.ENV",
                "a/b.env",
                "skip.env.dds",
                "other/a.env",
                "x",
            ]
            .into_iter(),
        );
        assert_eq!(paths, ["other/a.env", "a/b.env", "z/b.env"]);
        assert_eq!(matching(&paths, "B.ENV  Z/"), ["z/b.env"]);
        assert_eq!(matching(&paths, "").len(), 3);
    }

    #[test]
    fn manual_choice_works_without_monsters_and_survives_automatic_updates() {
        let mut picker = Picker::default();
        assert_eq!(picker.path(None), None);
        picker.selection = Selection::File("town.env".into());
        assert_eq!(picker.path(None), Some("town.env"));
        assert_eq!(picker.path(Some("other.env")), Some("town.env"));
        picker.selection = Selection::Studio;
        assert_eq!(picker.path(Some("other.env")), None);
        picker.selection = Selection::Auto;
        assert_eq!(picker.path(Some("other.env")), Some("other.env"));
    }

    #[test]
    fn popup_applies_a_selection_and_studio_clears_it() {
        fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text().starts_with(label) => {
                    Some(t.visual_bounding_rect().center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, label)),
                _ => None,
            }
        }
        let ctx = egui::Context::default();
        let index = Arc::new(Index::default());
        let mut picker = Picker {
            started: true,
            paths: vec!["area/town.env".into()],
            ..Default::default()
        };
        for (label, expected) in [
            ("Choose .env", None),
            ("town.env", Some("area/town.env")),
            ("Studio", None),
        ] {
            let mut pos = egui::Pos2::ZERO;
            for step in 0..5 {
                let events = match step {
                    0 | 1 => vec![],
                    2 => vec![egui::Event::PointerMoved(pos)],
                    _ => vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: step == 3,
                        modifiers: egui::Modifiers::NONE,
                    }],
                };
                let output = crate::ui::run_ui(
                    &ctx,
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            egui::Panel::top("character_environment").show(ui, |ui| {
                                picker.show(ui, &index, None);
                            });
                        });
                    },
                );
                if step == 1 {
                    pos = output
                        .shapes
                        .iter()
                        .find_map(|s| find(&s.shape, label))
                        .unwrap_or_else(|| panic!("missing {label}"));
                }
            }
            assert_eq!(picker.path(None), expected, "{label}");
        }
    }

    #[test]
    #[ignore = "requires a configured game installation"]
    fn installed_environment_catalog_loads_cube_maps() {
        use crate::ui::mesh_preview::lighting::Lighting;
        let (reader, steam, index) = crate::parsers::real_install();
        let paths = catalog(index.files.values().map(|f| f.path.as_str()));
        let files =
            crate::bundles::extract::extract_many(&paths, &index, reader.as_ref(), steam.as_ref());
        let parsed = files
            .iter()
            .flatten()
            .filter(|data| {
                crate::parsers::env::Environment::parse(&crate::parsers::utils::decode_text_lossy(
                    data,
                ))
                .is_some()
            })
            .count();
        println!("{} environment files, {} parsed", paths.len(), parsed);
        assert_eq!(paths.len(), parsed);
        let load = |path: &str| {
            let info = crate::bundles::extract::find_file_info_by_path(&index, path)?;
            crate::bundles::extract::extract_bundle_file_sync(
                info,
                &index,
                reader.as_ref(),
                steam.as_ref(),
            )
        };
        let light = paths
            .iter()
            .find_map(|p| {
                Lighting::load(p, &load).filter(|l| l.diffuse.is_some() && l.specular.is_some())
            })
            .expect("an environment with both cubes");
        println!("Loaded both cubes for {}", light.path);
        let schema =
            crate::cli::load_schema(crate::settings::AppSettings::load().schema_local_path)
                .unwrap();
        let path = paths
            .iter()
            .find(|p| p.ends_with("microtransactionequipscene_act1.env"))
            .unwrap();
        let mut equip = Lighting::load(path, &load).unwrap();
        equip.load_backdrop(&schema, &load);
        assert!(
            equip
                .backdrop
                .as_ref()
                .is_some_and(|m| !m.indices.is_empty()),
            "missing backdrop for {path}"
        );
        let town =
            Lighting::load("metadata/environmentsettings/gallows/1_town.env", &load).unwrap();
        assert!(town.noise.is_some());
        assert!(
            town.env.table.is_some(),
            "missing LUT {:?}",
            town.env.grading
        );
        let storm = Lighting::load("metadata/environmentsettings/gallows/1_14.env", &load).unwrap();
        assert!(
            storm.weather.is_some(),
            "missing weather {:?}",
            storm.env.particle
        );
    }
}
