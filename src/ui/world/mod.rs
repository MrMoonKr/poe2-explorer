//! World editor with OpenGL and an optional static WGPU preview.
use crate::ui::content_view::{json_body, dds_payload, decode_dds_rgba_sized};
use crate::bundles::extract::{extract_bundle_file_sync, find_file_info_by_path, resolve_texture_path};
use crate::ggpk::reader::GgpkReader;
use std::collections::HashMap;
pub mod animated_object_viewer;
pub mod effects;
pub mod hideout_viewer;
pub mod hideout_editor;
pub mod hideouts_page;
pub mod levels_page;
pub mod material_viewer;
pub mod mesh_preview;
mod window;
pub use window::{Links, run};

fn use_wgpu() -> bool {
    std::env::args_os().any(|arg| arg == "--wgpu")
}

pub struct WgpuWorld {
    pub(crate) mesh: crate::ui::mesh_preview::MeshData,
    pub(crate) lighting: Option<std::sync::Arc<crate::ui::mesh_preview::lighting::Lighting>>,
}

impl WgpuWorld {
    pub(crate) fn take(built: &mut hideout_viewer::Hideout, one: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        let mesh = built.scene.take()?.into();
        let lighting = built.env.as_deref().and_then(|path| crate::ui::mesh_preview::lighting::Lighting::load(path,one)).map(|mut light| {
            if let Some(source) = &built.lighting {
                let mut lamps = source.lights.clone();
                let impact = |l: &mesh_preview::PointLight| l.radius * l.radius * l.colour.iter().sum::<f32>();
                lamps.sort_by(|a,b| impact(b).total_cmp(&impact(a)));
                lamps.truncate(32);
                light.lamps = lamps.into();
            }
            std::sync::Arc::new(light)
        });
        Some(Self {mesh,lighting})
    }
}

#[derive(Default)]
pub struct Scene {
    inspector: crate::ui::mesh_preview::lighting::Inspector,
    preview_textures: Background<crate::ui::mesh_preview::Material, std::sync::Arc<crate::ui::mesh_preview::Material>>,
    preview_states: HashMap<u64,crate::ui::mesh_preview::MeshPreviewState>,
    pub opened: Option<String>,
    mesh_textures: Background<crate::ui::world::mesh_preview::Material, std::sync::Arc<crate::ui::world::mesh_preview::Material>>,
    mesh_view_state: HashMap<u64, crate::ui::world::mesh_preview::MeshPreviewState>,
    hideouts: Vec<(u64, u64, HideoutSlot)>,
    doodad_catalog: std::sync::Arc<std::sync::Mutex<Option<DoodadCatalogCache>>>,
    doodad_catalog_loading: Option<(usize, bool)>,
    music_catalog: std::sync::Arc<std::sync::Mutex<Option<MusicCatalogCache>>>,
    level_audio_playing: Option<crate::ui::world::hideout_viewer::AudioSource>,
    level_audio_decoding: Option<crate::ui::world::hideout_viewer::AudioSource>,
    level_audio_rx: Option<std::sync::mpsc::Receiver<(crate::ui::world::hideout_viewer::AudioSource, Result<Vec<u8>, String>)>>,
    level_audio_loop: bool,
    pub schema: Option<crate::dat::schema::Schema>,
    audio_device: Option<rodio::MixerDeviceSink>,
    audio_sink: Option<rodio::Player>,
    pub last_error: Option<String>,
    pub steam_loader: Option<crate::bundles::steam::SteamBundleLoader>,
    pub audio_volume: f32,
}
impl Scene {
    fn open_path(&mut self, _: &crate::bundles::index::Index, path: &str) {
        self.opened = Some(path.to_string());
    }
    fn play_audio_bytes_opt(&mut self, bytes: Vec<u8>, looped: bool) {
        use rodio::Source;
        if self.audio_device.is_none() {
            if let Ok(device) = rodio::DeviceSinkBuilder::open_default_sink() {
                self.audio_device = Some(device);
            }
        }
        if let Some(device) = &self.audio_device {
            match rodio::Decoder::new(std::io::Cursor::new(bytes)) {
                Ok(decoder) => {
                    let sink = rodio::Player::connect_new(device.mixer());
                    sink.set_volume(self.audio_volume);
                    if looped {
                        sink.append(decoder.repeat_infinite());
                    } else {
                        sink.append(decoder);
                    }
                    sink.play();
                    self.audio_sink = Some(sink);
                }
                Err(e) => self.last_error = Some(format!("Failed to decode audio stream: {}", e)),
            }
        } else {
            self.last_error = Some("No audio output device available".to_string());
        }
    }

    fn poll_level_audio(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.level_audio_rx {
            match rx.try_recv() {
                Ok((source, Ok(bytes))) => {
                    self.level_audio_rx = None;
                    self.level_audio_decoding = None;
                    let looped = self.level_audio_loop;
                    self.play_audio_bytes_opt(bytes, looped);
                    self.level_audio_playing = Some(source);
                }
                Ok((_, Err(err))) => {
                    self.level_audio_rx = None;
                    self.level_audio_decoding = None;
                    self.last_error = Some(err);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.level_audio_rx = None;
                    self.level_audio_decoding = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                }
            }
        }
        if self.level_audio_playing.is_some() {
            let still_playing = self.audio_sink.as_ref().is_some_and(|s| !s.empty());
            if !still_playing {
                self.level_audio_playing = None;
            }
        }
    }

    fn start_level_audio(
        &mut self,
        source: crate::ui::world::hideout_viewer::AudioSource,
        reader: Option<std::sync::Arc<GgpkReader>>,
        index: &std::sync::Arc<crate::bundles::index::Index>,
    ) {
        if let Some(sink) = self.audio_sink.take() {
            sink.stop();
        }
        self.level_audio_playing = None;
        self.level_audio_decoding = Some(source.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        self.level_audio_rx = Some(rx);
        let (index, steam) = (index.clone(), self.steam_loader.clone());
        std::thread::spawn(move || {
            let read = |p: &str| -> Option<Vec<u8>> {
                let fi = find_file_info_by_path(&index, p)?;
                extract_bundle_file_sync(fi, &index, reader.as_deref(), steam.as_ref())
            };
            let result = match &source {
                crate::ui::world::hideout_viewer::AudioSource::File(path) => {
                    read(path).ok_or_else(|| format!("Could not read audio file {path}"))
                }
                crate::ui::world::hideout_viewer::AudioSource::BankStream { bank, stream_index, .. } => {
                    match read(bank) {
                        Some(raw) => crate::parsers::fmod_bank::decode_stream(&raw, *stream_index),
                        None => Err(format!("Could not read audio bank {bank}")),
                    }
                }
            };
            let _ = tx.send((source, result));
        });
    }
    fn ensure_mesh_textures(&mut self, reader: Option<std::sync::Arc<GgpkReader>>, index: &std::sync::Arc<crate::bundles::index::Index>, materials: Vec<String>) {
        let Some((missing, tx)) = self.mesh_textures.start(materials) else { return };
        let index = index.clone();
        let steam = self.steam_loader.clone();
        std::thread::spawn(move || {
            let _ = tx.send(fetch_mesh_textures(reader.as_deref(), &index, steam.as_ref(), missing));
        });
    }
    fn ensure_hideout(&mut self, hash: u64, view_id: u64, build: Build, is_poe2: bool, reader: Option<std::sync::Arc<GgpkReader>>, index: &std::sync::Arc<crate::bundles::index::Index>) {
        if self.hideouts.iter().any(|(h, _, _)| *h == hash) {
            return;
        }
        // Keep the previous ready build for the same hideout view visible while an edit rebuilds in the background.
        let previous = self
            .hideouts
            .iter()
            .rev()
            .find(|(_, vid, _)| *vid == view_id)
            .and_then(|(_, _, slot)| match slot {
                HideoutSlot::Ready(h) => Some(h.clone()),
                HideoutSlot::Loading(_, _, prev) => prev.clone(),
            });
        let (tx, rx) = std::sync::mpsc::channel();
        let progress = std::sync::Arc::new(crate::ui::world::hideout_viewer::BuildProgress::new());
        let worker_progress = progress.clone();
        let (index, steam, schema, catalog_cache, music_cache) = (
            index.clone(),
            self.steam_loader.clone(),
            self.schema.clone(),
            self.doodad_catalog.clone(),
            self.music_catalog.clone(),
        );
        std::thread::spawn(move || {
            let by_file = crate::bundles::extract::FileByFile::new(&index, reader.as_deref(), steam.as_ref());
            let one = |p: &str| by_file.read(p);
            let many = |paths: &[String]| crate::bundles::extract::extract_many(paths, &index, reader.as_deref(), steam.as_ref());
            let files = crate::ui::world::hideout_viewer::Files { one: &one, many: &many, progress: Some(&worker_progress) };
            let load_catalog = || -> Option<std::sync::Arc<crate::parsers::hideout::DoodadCatalog>> {
                let schema = schema.as_ref()?;
                let key = (std::sync::Arc::as_ptr(&index) as usize, is_poe2);
                if let Ok(known) = catalog_cache.lock() {
                    if let Some((k, c)) = known.as_ref() {
                        if *k == key {
                            return Some(c.clone());
                        }
                    }
                }
                let built = std::sync::Arc::new(crate::parsers::hideout::DoodadCatalog::load(&one, schema, is_poe2));
                if let Ok(mut known) = catalog_cache.lock() {
                    *known = Some((key, built.clone()));
                }
                Some(built)
            };
            let load_music = || -> Option<std::sync::Arc<HashMap<String, crate::ui::world::hideout_viewer::MusicEntry>>> {
                let schema = schema.as_ref()?;
                let key = (std::sync::Arc::as_ptr(&index) as usize, is_poe2);
                let mut known = music_cache.lock().ok()?;
                if known.as_ref().is_none_or(|(k, _)| *k != key) {
                    *known = Some((key, std::sync::Arc::new(crate::ui::world::hideout_viewer::load_music_map(&one, schema, is_poe2))));
                }
                known.as_ref().map(|(_, c)| c.clone())
            };
            let (mut built, client) = match build {
                Build::Area(area, held, decorations) => {
                    let parsed_preset = match &decorations {
                        crate::ui::world::hideouts_page::HideoutDecorations::Preset(path) => one(path)
                            .map(|b| crate::parsers::utils::decode_text_lossy(&b))
                            .and_then(|t| crate::parsers::hideout::parse(&t).ok()),
                        _ => None,
                    };
                    let custom = match &decorations {
                        crate::ui::world::hideouts_page::HideoutDecorations::Loaded(file) => Some(file.as_ref()),
                        _ => None,
                    };
                    let active = custom.or(parsed_preset.as_ref());
                    let catalog = active.is_some().then(load_catalog).flatten();
                    (crate::ui::world::hideout_viewer::Hideout::area_with_hideout(&area.name, &area.graph, &area.env, area.seeded(), &held, active, catalog.as_deref(), &files), None)
                }
                Build::Generated(area, layout, held, client, decorations) => {
                    let parsed_preset = match &decorations {
                        crate::ui::world::hideouts_page::HideoutDecorations::Preset(path) => one(path)
                            .map(|b| crate::parsers::utils::decode_text_lossy(&b))
                            .and_then(|t| crate::parsers::hideout::parse(&t).ok()),
                        _ => None,
                    };
                    let custom = match &decorations {
                        crate::ui::world::hideouts_page::HideoutDecorations::Loaded(file) => Some(file.as_ref()),
                        _ => None,
                    };
                    let active = custom.or(parsed_preset.as_ref());
                    let catalog = active.is_some().then(load_catalog).flatten();
                    (crate::ui::world::hideout_viewer::Hideout::generated_with_hideout(&area.name, &layout, &area.graph, &area.env, &held, active, catalog.as_deref(), &files), client)
                }
            };
            if let Some(lighting) = built.lighting.as_ref() {
                if lighting.env.audio.music.is_some() || lighting.env.audio.ambient_sound.is_some() {
                    let music = load_music();
                    built.audio = crate::ui::world::hideout_viewer::resolve_level_audio(&lighting.env, music.as_deref(), &index, &one);
                }
            }
            if use_wgpu() {
                built.preview = WgpuWorld::take(&mut built,&one);
                built.lighting = None;
            }
            let built = std::sync::Arc::new(built);
            let _ = tx.send(built.clone());
            // The client names the area's shaders once the area is shown, since the first time on a patch takes it most of a minute.
            if let (Some((install, keep)), Some(lighting)) = (client, built.lighting.as_ref()) {
                let shading = (|| {
                    let exe = window::client_path(Some(&install), &keep)?;
                    let bytes = std::fs::read(&exe).map_err(|e| format!("{}: {e}", exe.display()))?;
                    let by_file = crate::bundles::extract::FileByFile::new(&index, reader.as_deref(), steam.as_ref());
                    let (read, holds, list) = (|p: &str| by_file.read(p), |p: &str| by_file.holds(p), |p: &str| by_file.list(p));
                    crate::ui::world::hideout_viewer::shade(&built, &bytes, crate::level_gen::client::Source { read: &read, holds: &holds, list: &list }, &keep, &files)
                })();
                let _ = lighting.game.set(std::sync::Arc::new(shading.unwrap_or_else(crate::ui::world::mesh_preview::GameShading::left_out)));
            }
        });
        self.hideouts.push((hash, view_id, HideoutSlot::Loading(rx, progress, previous)));
        // A hideout's ground runs to millions of triangles, so only the last two opened are kept.
        while self.hideouts.len() > 2 {
            self.hideouts.remove(0);
        }
    }

    /// Returns the ready hideout (and any in-flight rebuild progress), or live loading progress when no previous scene exists.
    fn hideout(
        &mut self,
        ctx: &egui::Context,
        hash: u64,
    ) -> Result<(std::sync::Arc<crate::ui::world::hideout_viewer::Hideout>, Option<std::sync::Arc<crate::ui::world::hideout_viewer::BuildProgress>>), Option<std::sync::Arc<crate::ui::world::hideout_viewer::BuildProgress>>> {
        let Some((_, _, slot)) = self.hideouts.iter_mut().find(|(h, _, _)| *h == hash) else {
            return Err(None);
        };
        if let HideoutSlot::Loading(rx, progress, previous) = slot {
            match rx.try_recv() {
                Ok(built) => *slot = HideoutSlot::Ready(built),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let mut failed = crate::ui::world::hideout_viewer::Hideout::empty();
                    failed.left_out.push("Building it stopped with an error.".to_string());
                    *slot = HideoutSlot::Ready(std::sync::Arc::new(failed));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                    if let Some(prev) = previous.clone() {
                        return Ok((prev, Some(progress.clone())));
                    }
                    return Err(Some(progress.clone()));
                }
            }
        }
        match slot {
            HideoutSlot::Ready(built) => Ok((built.clone(), None)),
            HideoutSlot::Loading(_, progress, prev) => match prev {
                Some(h) => Ok((h.clone(), Some(progress.clone()))),
                None => Err(Some(progress.clone())),
            },
        }
    }

    /// Loads `HideoutDoodads` off the UI thread once per install so the editor catalog is ready immediately.
    fn ensure_doodad_catalog(
        &mut self,
        ctx: &egui::Context,
        is_poe2: bool,
        reader: Option<std::sync::Arc<GgpkReader>>,
        index: &std::sync::Arc<crate::bundles::index::Index>,
    ) {
        let key = (std::sync::Arc::as_ptr(index) as usize, is_poe2);
        if self.cached_doodad_catalog(index, is_poe2).is_some() {
            if self.doodad_catalog_loading == Some(key) {
                self.doodad_catalog_loading = None;
            }
            return;
        }
        let Some(schema) = self.schema.clone() else { return };
        if self.doodad_catalog_loading == Some(key) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        self.doodad_catalog_loading = Some(key);
        let (index, steam, catalog_cache, ctx) = (
            index.clone(),
            self.steam_loader.clone(),
            self.doodad_catalog.clone(),
            ctx.clone(),
        );
        std::thread::spawn(move || {
            let by_file = crate::bundles::extract::FileByFile::new(&index, reader.as_deref(), steam.as_ref());
            let one = |p: &str| by_file.read(p);
            let built = std::sync::Arc::new(crate::parsers::hideout::DoodadCatalog::load(&one, &schema, is_poe2));
            if let Ok(mut known) = catalog_cache.lock() {
                *known = Some((key, built));
            }
            ctx.request_repaint();
        });
    }

    /// Returns the cached HideoutDoodads catalog if already loaded for this install.
    fn cached_doodad_catalog(&self, index: &std::sync::Arc<crate::bundles::index::Index>, is_poe2: bool) -> Option<std::sync::Arc<crate::parsers::hideout::DoodadCatalog>> {
        let key = (std::sync::Arc::as_ptr(index) as usize, is_poe2);
        let guard = self.doodad_catalog.try_lock().ok()?;
        guard.as_ref().filter(|(k, _)| *k == key).map(|(_, c)| c.clone())
    }

    /// A hideout or tile in 3D, or a note while it is built.
    /// The Levels page's area laid out like a hideout, under a key of its own for each set of quest flags held; the flags that change it once it is built.
    #[allow(clippy::too_many_arguments)]
    pub fn show_level(
        &mut self,
        ui: &mut egui::Ui,
        area: &crate::ui::world::levels_page::Area,
        held: &[String],
        decorations: crate::ui::world::hideouts_page::HideoutDecorations,
        editor: Option<&mut crate::ui::world::hideout_editor::HideoutEditor>,
        is_poe2: bool,
        reader: Option<std::sync::Arc<GgpkReader>>,
        index: &std::sync::Arc<crate::bundles::index::Index>,
    ) -> Option<Vec<String>> {
        use std::hash::{Hash, Hasher};
        if area.group == crate::ui::world::levels_page::Group::Hideout || editor.is_some() {
            self.ensure_doodad_catalog(ui.ctx(), is_poe2, reader.clone(), index);
        }
        let mut cam_hasher = std::hash::DefaultHasher::new();
        ("level", &area.graph, &area.name).hash(&mut cam_hasher);
        let view_id = cam_hasher.finish();

        let mut hasher = std::hash::DefaultHasher::new();
        ("level", &area.graph, &area.name, held).hash(&mut hasher);
        match &decorations {
            crate::ui::world::hideouts_page::HideoutDecorations::None => 0u8.hash(&mut hasher),
            crate::ui::world::hideouts_page::HideoutDecorations::Preset(p) => (1u8, p).hash(&mut hasher),
            crate::ui::world::hideouts_page::HideoutDecorations::Loaded(f) => (2u8, f.as_ref()).hash(&mut hasher),
        }
        // The Levels page stands in for `show`, which is where textures are otherwise taken in.
        self.mesh_textures.poll(ui.ctx(), |_, material| std::sync::Arc::new(material));
        self.show_built(ui, hasher.finish(), view_id, Build::Area(area.clone(), held.to_vec(), decorations), editor, is_poe2, false, reader, index)
    }

    /// An area as the client's generator laid it out, under a key of its own for each seed and set of quest flags held; the flags that change it once it is built.
    /// Shows a level the client laid out; `client` is the install the client sits in and the folder this patch's client runs are kept in, for the game's own shaders.
    #[allow(clippy::too_many_arguments)]
    pub fn show_generated(&mut self, ui: &mut egui::Ui, area: &crate::ui::world::levels_page::Area, layout: &std::sync::Arc<crate::level_gen::client::Layout>, held: &[String], client: Option<(std::path::PathBuf, std::path::PathBuf)>, is_poe2: bool, reader: Option<std::sync::Arc<GgpkReader>>, index: &std::sync::Arc<crate::bundles::index::Index>) -> Option<Vec<String>> {
        self.show_generated_hideout(ui, area, layout, held, crate::ui::world::hideouts_page::HideoutDecorations::None, None, client, is_poe2, reader, index)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show_generated_hideout(
        &mut self,
        ui: &mut egui::Ui,
        area: &crate::ui::world::levels_page::Area,
        layout: &std::sync::Arc<crate::level_gen::client::Layout>,
        held: &[String],
        decorations: crate::ui::world::hideouts_page::HideoutDecorations,
        editor: Option<&mut crate::ui::world::hideout_editor::HideoutEditor>,
        client: Option<(std::path::PathBuf, std::path::PathBuf)>,
        is_poe2: bool,
        reader: Option<std::sync::Arc<GgpkReader>>,
        index: &std::sync::Arc<crate::bundles::index::Index>,
    ) -> Option<Vec<String>> {
        use std::hash::{Hash, Hasher};
        if area.group == crate::ui::world::levels_page::Group::Hideout || editor.is_some() {
            self.ensure_doodad_catalog(ui.ctx(), is_poe2, reader.clone(), index);
        }
        let mut cam_hasher = std::hash::DefaultHasher::new();
        ("generated", &area.id, layout.level, layout.seed).hash(&mut cam_hasher);
        let view_id = cam_hasher.finish();

        let mut hasher = std::hash::DefaultHasher::new();
        ("generated", &area.id, layout.level, layout.seed, held).hash(&mut hasher);
        match &decorations {
            crate::ui::world::hideouts_page::HideoutDecorations::None => 0u8.hash(&mut hasher),
            crate::ui::world::hideouts_page::HideoutDecorations::Preset(p) => (1u8, p).hash(&mut hasher),
            crate::ui::world::hideouts_page::HideoutDecorations::Loaded(f) => (2u8, f.as_ref()).hash(&mut hasher),
        }
        self.mesh_textures.poll(ui.ctx(), |_, material| std::sync::Arc::new(material));
        self.show_built(ui, hasher.finish(), view_id, Build::Generated(area.clone(), layout.clone(), held.to_vec(), client, decorations), editor, is_poe2, false, reader, index)
    }
    fn show_built(
        &mut self,
        ui: &mut egui::Ui,
        hash: u64,
        view_id: u64,
        build: Build,
        editor: Option<&mut crate::ui::world::hideout_editor::HideoutEditor>,
        is_poe2: bool,
        show_title: bool,
        reader: Option<std::sync::Arc<GgpkReader>>,
        index: &std::sync::Arc<crate::bundles::index::Index>,
    ) -> Option<Vec<String>> {
        self.poll_level_audio(ui.ctx());
        self.ensure_hideout(hash, view_id, build, is_poe2, reader.clone(), index);
        let (hideout, updating_progress) = match self.hideout(ui.ctx(), hash) {
            Ok(ready) => ready,
            Err(progress) => {
                let dark = ui.visuals().dark_mode;
                let avail = ui.available_size();
                let card_w = 340.0_f32.min((avail.x - 32.0).max(200.0));
                let card_h = 92.0_f32;
                let top_pad = ((avail.y - card_h) * 0.42).max(16.0);
                ui.add_space(top_pad);
                ui.horizontal(|ui| {
                    let left_pad = ((ui.available_width() - card_w) * 0.5).max(8.0);
                    ui.add_space(left_pad);
                    egui::Frame::NONE
                        .fill(if dark { egui::Color32::from_rgb(24, 24, 30) } else { egui::Color32::from_rgb(244, 245, 249) })
                        .stroke(egui::Stroke::new(1.0_f32, if dark { egui::Color32::from_rgb(46, 46, 56) } else { egui::Color32::from_rgb(218, 221, 230) }))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(16, 14))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                let inner_w = card_w - 32.0;
                                ui.set_width(inner_w);
                                if let Some(p) = progress {
                                    let (stage, done, total, frac, elapsed) = p.snapshot();
                                    ui.horizontal(|ui| {
                                        let heading = if total > 0 { format!("{stage} ({done} / {total})") } else { stage.to_string() };
                                        ui.strong(heading);
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(egui::RichText::new(format!("{:.1} s", elapsed)).small().weak());
                                        });
                                    });
                                    ui.add_space(8.0);
                                    ui.add(egui::ProgressBar::new(frac).desired_width(inner_w).show_percentage());
                                } else {
                                    ui.label(egui::RichText::new("Placing tiles").weak());
                                }
                            });
                        });
                });
                return None;
            }
        };
        if let Some(scene) = &hideout.preview {
            use crate::ui::mesh_preview::{MeshPreview,MeshPreviewState,Room};
            self.preview_textures.poll(ui.ctx(),|_,material| std::sync::Arc::new(material));
            let state = self.preview_states.entry(view_id).or_insert_with(MeshPreviewState::looking_down);
            let mut wanted = Vec::new();
            ui.label("WGPU world preview (static geometry)");
            let lighting = scene.lighting.clone().map(|l| self.inspector.inspect(ui,l));
            let room = Room { lighting:lighting.as_ref(),..Default::default() };
            MeshPreview::show_posed_in(ui, view_id, &scene.mesh,None,&room,state,&self.preview_textures.cache,&mut wanted);
            if let Some((missing,tx)) = self.preview_textures.start(wanted) {
                let (index,steam) = (index.clone(),self.steam_loader.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(crate::ui::content_view::fetch_mesh_textures(reader.as_deref(),&index,steam.as_ref(),missing));
                });
            }
            return None;
        }
        let catalog = editor.is_some().then(|| self.cached_doodad_catalog(index, is_poe2)).flatten();
        let state = self.mesh_view_state.entry(view_id).or_insert_with(crate::ui::world::mesh_preview::MeshPreviewState::looking_down);
        let mut wanted = Vec::new();
        let audio_state = crate::ui::world::hideout_viewer::AudioViewState {
            playing: self.level_audio_playing.as_ref(),
            decoding: self.level_audio_decoding.as_ref(),
            looping: self.level_audio_loop,
            show_title,
        };
        let editor_arg = editor.map(|ed| (ed, catalog.as_deref()));
        let action = crate::ui::world::hideout_viewer::HideoutViewer::show(ui, view_id, &hideout, state, &self.mesh_textures.cache, &mut wanted, &audio_state, updating_progress.as_deref(), editor_arg);
        self.ensure_mesh_textures(reader.clone(), index, wanted);
        if action.toggle_loop {
            self.level_audio_loop = !self.level_audio_loop;
        }
        if action.stop_audio {
            if let Some(sink) = self.audio_sink.take() {
                sink.stop();
            }
            self.level_audio_playing = None;
            self.level_audio_decoding = None;
            self.level_audio_rx = None;
        }
        if let Some(source) = action.play_audio {
            self.start_level_audio(source, reader, index);
        }
        if let Some(p) = action.opened {
            self.open_path(index, &p);
        }
        Some(hideout.story_flags.clone())
    }
}
type DoodadCatalogCache = ((usize, bool), std::sync::Arc<crate::parsers::hideout::DoodadCatalog>);
type MusicCatalogCache = ((usize, bool), std::sync::Arc<HashMap<String, crate::ui::world::hideout_viewer::MusicEntry>>);
type Batch<D> = Vec<(String, Option<D>)>;

/// Inputs for the scene worker.
enum Build {
    /// An area of the Levels page, with the quest flags its objects are drawn for and optional hideout decorations.
    Area(crate::ui::world::levels_page::Area, Vec<String>, crate::ui::world::hideouts_page::HideoutDecorations),
    Generated(crate::ui::world::levels_page::Area, std::sync::Arc<crate::level_gen::client::Layout>, Vec<String>, Option<(std::path::PathBuf, std::path::PathBuf)>, crate::ui::world::hideouts_page::HideoutDecorations),
}

enum HideoutSlot {
    Loading(
        std::sync::mpsc::Receiver<std::sync::Arc<crate::ui::world::hideout_viewer::Hideout>>,
        std::sync::Arc<crate::ui::world::hideout_viewer::BuildProgress>,
        Option<std::sync::Arc<crate::ui::world::hideout_viewer::Hideout>>,
    ),
    Ready(std::sync::Arc<crate::ui::world::hideout_viewer::Hideout>),
}

/// What a worker thread decodes one batch at a time, kept by path (`None` = it could not be decoded), the oldest dropped past `limit`.
struct Background<D, T> {
    cache: HashMap<String, Option<T>>,
    order: Vec<String>,
    pending: std::collections::HashSet<String>,
    rx: Option<std::sync::mpsc::Receiver<Batch<D>>>,
    limit: usize,
    active_keep: usize,
}

impl<D, T> Background<D, T> {
    fn new(limit: usize) -> Self {
        Self { cache: HashMap::new(), order: Vec::new(), pending: std::collections::HashSet::new(), rx: None, limit, active_keep: limit }
    }

    fn touch(&mut self, path: &str) {
        if let Some(pos) = self.order.iter().position(|p| p == path) {
            let item = self.order.remove(pos);
            self.order.push(item);
        }
    }

    /// The paths neither decoded nor on their way, and where to send them once decoded; `None` while a batch is out.
    fn start(&mut self, mut paths: Vec<String>) -> Option<(Vec<String>, std::sync::mpsc::Sender<Batch<D>>)> {
        paths.sort();
        paths.dedup();
        self.active_keep = self.limit.max(paths.len());
        let mut missing = Vec::new();
        for p in paths {
            if self.cache.contains_key(&p) {
                self.touch(&p);
            } else if !self.pending.contains(&p) {
                missing.push(p);
            }
        }
        if self.rx.is_some() || missing.is_empty() {
            return None;
        }
        self.pending.extend(missing.iter().cloned());
        let (tx, rx) = std::sync::mpsc::channel();
        self.rx = Some(rx);
        Some((missing, tx))
    }

    fn poll(&mut self, ctx: &egui::Context, keep: impl Fn(&str, D) -> T) {
        let Some(rx) = &self.rx else { return };
        // A finished batch raises no input event, so the wait for one has to ask for its own frames.
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        match rx.try_recv() {
            Ok(batch) => {
                self.rx = None;
                for (path, decoded) in batch {
                    self.pending.remove(&path);
                    let kept = decoded.map(|decoded| keep(&path, decoded));
                    if self.cache.insert(path.clone(), kept).is_some() {
                        self.touch(&path);
                    } else {
                        self.order.push(path);
                    }
                }
                let cap = self.limit.max(self.active_keep);
                while self.order.len() > cap {
                    let old = self.order.remove(0);
                    self.cache.remove(&old);
                }
                ctx.request_repaint();
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.rx = None;
                self.pending.clear();
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }
}

/// What each material gives the 3D preview: its colour texture and its surface map, decoded.
fn fetch_mesh_textures(
    reader: Option<&GgpkReader>,
    index: &crate::bundles::index::Index,
    steam_loader: Option<&crate::bundles::steam::SteamBundleLoader>,
    materials: Vec<String>,
) -> Batch<crate::ui::world::mesh_preview::Material> {
    use crate::ui::world::material_viewer::{alpha_cut, colour_texture, glow, graph_colour_texture, graph_paths, is_depth_override, is_minimap_only, is_opaque, is_opaque_pass, is_shadow_only, is_transparent_mask, is_water, is_water_path, own_alpha_cut, surface_texture, ALPHA_CUT};
    use crate::ui::world::mesh_preview::{GlowMap, Material, MeshTexture};
    use rayon::iter::{IntoParallelIterator, ParallelIterator};
    // A whole room asks for hundreds of materials at once, which at full size would not fit in memory.
    let largest = match materials.len() {
        0..=16 => 1024,
        17..=64 => 512,
        _ => 256,
    };
    let by_file = crate::bundles::extract::FileByFile::new(index, reader, steam_loader);
    // PoE 2 keeps some textures only as a `.dds.header` stub of their smallest mips.
    let decode = |texture: &str| {
        let info = resolve_texture_path(index, texture).or_else(|| find_file_info_by_path(index, &format!("{}.header", texture)))?;
        let bytes = by_file.read(&info.path)?;
        decode_dds_rgba_sized(dds_payload(&bytes), largest).map(|(image, _)| image)
    };
    let graph_cache = std::sync::Mutex::new(HashMap::<String, (Option<String>, Option<f32>, Option<String>)>::new());
    let graph_meta = |graph: &str| {
        let key = graph.to_ascii_lowercase();
        if let Some(known) = graph_cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return known.clone();
        }
        let meta = by_file
            .read(graph)
            .and_then(|bytes| serde_json::from_str::<serde_json::Value>(crate::parsers::utils::decode_text_lossy(&bytes).trim_start_matches('\u{feff}')).ok())
            .map_or((None, None, None), |g| (g["overriden_blend_mode"].as_str().map(str::to_string), own_alpha_cut(&g), graph_colour_texture(&g)));
        graph_cache.lock().unwrap_or_else(|e| e.into_inner()).insert(key, meta.clone());
        meta
    };
    let graph_blend = |graph: &str| graph_meta(graph).0;
    materials
        .into_par_iter()
        .map(|material| {
            // Effects ask for their textures by name, with no material around them.
            if material.to_ascii_lowercase().ends_with(".dds") {
                let colour = decode(&material).map(|image| MeshTexture::new(&image));
                return (material, colour.map(|colour| Material { colour: Some(colour), surface: None, glow: None, hidden: false, minimap_only: false, water: false, depth_override: false, opaque: false }));
            }
            let doc = by_file
                .read(&material)
                .and_then(|bytes| json_body(&crate::parsers::utils::decode_text_lossy(&bytes)));
            let read = doc.map(|(_, doc)| {
                let colour_path = colour_texture(&doc).or_else(|| graph_paths(&doc).iter().find_map(|g| graph_meta(g).2));
                let colour = colour_path.as_deref().and_then(decode).map(|mut image| {
                    // An opaque material keeps something other than coverage in its colour texture's alpha channel.
                    if is_opaque(&doc) {
                        image.pixels_mut().for_each(|pixel| pixel.0[3] = 255);
                    }
                    MeshTexture::cut_at(&image, alpha_cut(&doc, |graph| graph_meta(graph).1).unwrap_or(ALPHA_CUT))
                });
                let surface = surface_texture(&doc).and_then(|(texture, packing)| Some((MeshTexture::new(&decode(&texture)?), packing)));
                let glow_def = glow(&doc);
                let has_visual = colour_path.is_some() || glow_def.is_some();
                let glow = glow_def.and_then(|g| {
                    let mask = g.mask.as_deref().and_then(decode).map(|image| MeshTexture::new(&image));
                    Some(GlowMap { texture: MeshTexture::new(&decode(&g.texture)?), mask, colour: g.colour })
                });
                let (minimap_only, depth_override) = (is_minimap_only(&doc), is_depth_override(&doc, graph_blend));
                let water = is_water(&doc, graph_blend) || (!has_visual && is_water_path(&material));
                // A material that names no texture would be drawn in a colour of our own, which the game never shows.
                let hidden = minimap_only || depth_override || is_shadow_only(&doc) || is_transparent_mask(&doc) || (!has_visual && !water);
                Material { colour, surface, glow, hidden, minimap_only, water, depth_override, opaque: is_opaque_pass(&doc, graph_blend) }
            });
            (material, read)
        })
        .collect()
}


impl<D,T> Default for Background<D,T> {
    fn default() -> Self { Self::new(256) }
}
