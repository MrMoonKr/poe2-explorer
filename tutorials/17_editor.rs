use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::mpsc,
};

use eframe::egui;
use egui_dock::{DockArea, DockState, NodeIndex, TabViewer};
use glam::{Mat4, Vec3};
use notify::{RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};

use crate::{
    gpu::{Instance, Mesh, Uniform, SHADER_FILES},
    scene::{Entity, Scene},
    viewport::{self, Viewport},
    week13::import_mesh,
    week19::node,
    week20::Inspectable,
    week25::pick,
    week32::Swarm,
};

#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub enum Topic {
    Docking,
    SceneGraph,
    Hierarchy,
    Inspector,
    Assets,
    DragDrop,
    Serialization,
    Builder,
    Picking,
    Gizmo,
    Undo,
    MultiCamera,
    Reload,
    Console,
    Play,
    Final,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Tab {
    Scene,
    Game,
    Hierarchy,
    Inspector,
    Project,
    Console,
}

impl Tab {
    fn title(self) -> &'static str {
        match self {
            Self::Scene => "Scene",
            Self::Game => "Game",
            Self::Hierarchy => "Hierarchy",
            Self::Inspector => "Inspector",
            Self::Project => "Project",
            Self::Console => "Console",
        }
    }
}

fn layout(topic: Topic) -> DockState<Tab> {
    let mut dock = DockState::new(vec![Tab::Scene]);
    let tree = dock.main_surface_mut();
    let [scene, _] = tree.split_left(NodeIndex::root(), 0.22, vec![Tab::Hierarchy]);
    let [scene, _] = tree.split_right(scene, 0.73, vec![Tab::Inspector]);
    let mut bottom = vec![Tab::Project];
    if topic >= Topic::Console {
        bottom.push(Tab::Console);
    }
    let [scene, _] = tree.split_below(scene, 0.73, bottom);
    if topic >= Topic::MultiCamera {
        tree.split_right(scene, 0.5, vec![Tab::Game]);
    }
    dock
}

pub struct Editor {
    dock: DockState<Tab>,
    state: State,
}

struct State {
    topic: Topic,
    scene: Scene,
    selected: Option<usize>,
    scene_view: Viewport,
    game_view: Option<Viewport>,
    assets: Vec<PathBuf>,
    asset_root: Option<PathBuf>,
    asset_grid: bool,
    asset_watcher: Option<notify::RecommendedWatcher>,
    asset_changes: Option<mpsc::Receiver<notify::Result<notify::Event>>>,
    shader_watcher: Option<notify::RecommendedWatcher>,
    shader_changes: Option<mpsc::Receiver<notify::Result<notify::Event>>>,
    shader_dir: PathBuf,
    history: Vec<Scene>,
    redo: Vec<Scene>,
    edit_start: Option<Scene>,
    playing: Option<Scene>,
    load: Option<mpsc::Receiver<(PathBuf, Result<Mesh, String>)>>,
    status: Vec<String>,
    tracing: Option<mpsc::Receiver<String>>,
    filter: String,
    axis: usize,
    tool: Tool,
    show_instances: bool,
    swarm: Option<Swarm>,
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Move,
    Rotate,
    Scale,
}

impl Editor {
    pub fn new(context: &eframe::CreationContext<'_>, topic: Topic) -> Self {
        let render = context.wgpu_render_state.as_ref().expect("wgpu backend");
        let dock = context
            .storage
            .and_then(|storage| eframe::get_value(storage, "tutorial_dock"))
            .unwrap_or_else(|| layout(topic));
        let mut game_view = (topic >= Topic::MultiCamera).then(|| Viewport::new(render, true));
        if let Some(view) = &mut game_view {
            view.camera.yaw = -0.8;
            view.camera.pitch = 0.65;
        }
        let mut state = State {
            topic,
            scene: Scene::default(),
            selected: Some(0),
            scene_view: Viewport::new(render, true),
            game_view,
            assets: Vec::new(),
            asset_root: None,
            asset_grid: false,
            asset_watcher: None,
            asset_changes: None,
            shader_watcher: None,
            shader_changes: None,
            shader_dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")),
            history: Vec::new(),
            redo: Vec::new(),
            edit_start: None,
            playing: None,
            load: None,
            status: Vec::new(),
            filter: String::new(),
            tracing: (topic >= Topic::Console)
                .then(|| crate::week30::capture(context.egui_ctx.clone())),
            axis: 0,
            tool: Tool::Move,
            show_instances: false,
            swarm: (topic == Topic::Final).then(|| {
                let swarm = Swarm::new(render);
                swarm.update(render, 0.);
                swarm
            }),
        };
        if topic >= Topic::Reload {
            match watch(&state.shader_dir, context.egui_ctx.clone()) {
                Ok((watcher, events)) => {
                    state.shader_watcher = Some(watcher);
                    state.shader_changes = Some(events);
                }
                Err(error) => state.log(error),
            }
        }
        Self { dock, state }
    }
}

type FileEvents = mpsc::Receiver<notify::Result<notify::Event>>;

fn watch(
    path: &Path,
    context: egui::Context,
) -> Result<(notify::RecommendedWatcher, FileEvents), String> {
    let (send, receive) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(move |event| {
        let _ = send.send(event);
        context.request_repaint();
    })
    .map_err(|error| error.to_string())?;
    watcher
        .watch(path, RecursiveMode::NonRecursive)
        .map_err(|error| error.to_string())?;
    Ok((watcher, receive))
}

impl eframe::App for Editor {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, "tutorial_dock", &self.dock);
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let state = &mut self.state;
        let warnings: Vec<_> = state.tracing.iter().flat_map(|rx| rx.try_iter()).collect();
        for warning in warnings {
            state.log(warning);
        }
        if state
            .asset_changes
            .as_ref()
            .is_some_and(|events| events.try_iter().count() > 0)
        {
            state.scan_assets();
        }
        if state.shader_changes.as_ref().is_some_and(|events| {
            events
                .try_iter()
                .filter_map(Result::ok)
                .fold(false, |changed, event| {
                    changed
                        || event.paths.iter().any(|path| {
                            path.file_name()
                                .and_then(|name| name.to_str())
                                .is_some_and(|name| SHADER_FILES.contains(&name))
                        })
                })
        }) {
            state.reload_shader();
        }
        if let Some((path, result)) = state.load.as_ref().and_then(|rx| rx.try_recv().ok()) {
            state.load = None;
            state.install_mesh(path, result);
        }
        if state.playing.is_some() {
            let delta = ctx.input(|i| i.stable_dt).min(0.05);
            if let Some(entity) = state.scene.get_mut(0) {
                entity.angle += delta;
            }
            ctx.request_repaint();
        }
        if let Some(swarm) = state.swarm.as_ref().filter(|_| state.show_instances) {
            swarm.update(
                &state.scene_view.state,
                ctx.input(|i| (i.time % 3600.) as f32),
            );
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let shortcuts = ui.ctx().clone();
        let state = &mut self.state;
        if !shortcuts.egui_wants_keyboard_input() && state.playing.is_none() {
            if state.topic >= Topic::Undo {
                let undo = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Z);
                let redo = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Y);
                if shortcuts.input_mut(|i| i.consume_shortcut(&undo)) {
                    state.undo();
                }
                if shortcuts.input_mut(|i| i.consume_shortcut(&redo)) {
                    state.redo();
                }
            }
            if state.topic >= Topic::DragDrop {
                let save = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S);
                if state.topic >= Topic::Serialization
                    && shortcuts.input_mut(|i| i.consume_shortcut(&save))
                {
                    state.save_scene();
                }
            }
        }
        egui::Panel::top("editor_toolbar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                if state.topic >= Topic::DragDrop {
                    ui.add_enabled_ui(state.playing.is_none(), |ui| {
                        ui.menu_button("Scene", |ui| {
                            if ui.button("Add cube").clicked() {
                                state.remember(state.scene.clone());
                                state.selected =
                                    Some(state.scene.add(Entity::new("Cube", Vec3::ZERO, [1.; 3])));
                                ui.close();
                            }
                            if state.topic >= Topic::Serialization {
                                if ui.button("Open scene").clicked() {
                                    state.load_scene();
                                    ui.close();
                                }
                                if ui.button("Save scene").clicked() {
                                    state.save_scene();
                                    ui.close();
                                }
                            }
                        });
                    });
                }
                if state.topic >= Topic::Gizmo {
                    ui.selectable_value(&mut state.tool, Tool::Move, "Move");
                    ui.selectable_value(&mut state.tool, Tool::Rotate, "Rotate");
                    ui.selectable_value(&mut state.tool, Tool::Scale, "Scale");
                }
                if state.topic >= Topic::Undo {
                    let editing = state.playing.is_none();
                    if ui
                        .add_enabled(
                            editing && !state.history.is_empty(),
                            egui::Button::new("Undo"),
                        )
                        .clicked()
                    {
                        state.undo();
                    }
                    if ui
                        .add_enabled(editing && !state.redo.is_empty(), egui::Button::new("Redo"))
                        .clicked()
                    {
                        state.redo();
                    }
                }
                if state.topic >= Topic::Reload && ui.button("Reload WGSL").clicked() {
                    state.reload_shader();
                }
                if state.topic >= Topic::MultiCamera {
                    ui.menu_button("View", |ui| {
                        ui.add(
                            egui::Slider::new(&mut state.scene_view.exposure, -3.0..=3.0)
                                .text("Scene EV"),
                        );
                        if let Some(game) = &mut state.game_view {
                            ui.add(
                                egui::Slider::new(&mut game.exposure, -3.0..=3.0).text("Game EV"),
                            );
                        }
                    });
                }
                if state.topic >= Topic::Play {
                    if let Some(original) = &state.playing {
                        if ui.button("Stop").clicked() {
                            state.scene = original.clone();
                            state.playing = None;
                        }
                    } else if ui.button("Play").clicked() {
                        state.playing = Some(state.scene.clone());
                        ui.ctx().request_repaint();
                    }
                }
                if state.topic == Topic::Final {
                    ui.checkbox(&mut state.show_instances, "Compute instances");
                    let dt = ui.input(|i| i.stable_dt.max(0.0001));
                    ui.monospace(format!(
                        "{:.1} ms · GPU effect uses one instanced draw",
                        dt * 1000.
                    ));
                }
            });
        });
        egui::Panel::bottom("editor_status").show(ui, |ui| {
            if let Some(status) = state.status.last() {
                ui.label(status);
            }
        });
        egui::CentralPanel::default().show(ui, |ui| {
            DockArea::new(&mut self.dock).show_inside(ui, state);
        });
    }
}

impl State {
    fn log(&mut self, text: impl Into<String>) {
        self.status.push(text.into());
        if self.status.len() > 250 {
            self.status.remove(0);
        }
    }

    fn remember(&mut self, scene: Scene) {
        if self.topic >= Topic::Undo && self.playing.is_none() {
            self.history.push(scene);
            self.redo.clear();
        }
    }

    fn undo(&mut self) {
        if let Some(before) = self.history.pop() {
            self.redo.push(std::mem::replace(&mut self.scene, before));
        }
    }

    fn redo(&mut self) {
        if let Some(after) = self.redo.pop() {
            self.history.push(std::mem::replace(&mut self.scene, after));
        }
    }

    fn save_scene(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Scene", &["scene"])
            .set_file_name("example.scene")
            .save_file()
        {
            let result = self.scene.save(&path);
            self.log(result.map_or_else(|error| error, |_| format!("Saved {}", path.display())));
        }
    }

    fn load_scene(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Scene", &["scene"])
            .pick_file()
        {
            match Scene::load(&path) {
                Ok(scene) => {
                    let old = std::mem::replace(&mut self.scene, scene);
                    self.remember(old);
                    self.selected = self.scene.live().next().map(|(id, _)| id);
                    let assets: Vec<_> = self
                        .scene
                        .live()
                        .filter_map(|(_, entity)| entity.asset.clone())
                        .collect();
                    for asset in assets {
                        if !self.scene_view.has_asset(&asset) {
                            let result = import_mesh(&asset);
                            self.install_mesh(asset, result);
                        }
                    }
                    self.log(format!("Opened {}", path.display()));
                }
                Err(error) => self.log(error),
            }
        }
    }

    fn reload_shader(&mut self) {
        let result = SHADER_FILES
            .iter()
            .map(|file| std::fs::read_to_string(self.shader_dir.join(file)))
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(|error| error.to_string())
            .and_then(|sources| {
                let shader = sources.join("\n");
                self.scene_view.reload_shader(shader.clone())?;
                if let Some(view) = &mut self.game_view {
                    view.reload_shader(shader)?;
                }
                Ok(())
            });
        self.log(result.map_or_else(|error| error, |_| "Updated WGSL pipeline".into()));
    }

    fn scan_assets(&mut self) {
        self.assets.clear();
        let Some(directory) = &self.asset_root else {
            return;
        };
        let entries = match std::fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) => {
                self.log(error.to_string());
                return;
            }
        };
        self.assets
            .extend(entries.flatten().map(|entry| entry.path()).filter(|path| {
                path.is_dir()
                    || path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "glb" | "gltf"))
            }));
        self.assets.sort();
    }

    fn open_asset_dir(&mut self, directory: PathBuf, context: egui::Context) {
        match watch(&directory, context) {
            Ok((watcher, events)) => {
                self.asset_watcher = Some(watcher);
                self.asset_changes = Some(events);
            }
            Err(error) => {
                self.asset_watcher = None;
                self.asset_changes = None;
                self.log(error);
            }
        }
        self.asset_root = Some(directory);
        self.scan_assets();
    }

    fn install_mesh(&mut self, path: PathBuf, result: Result<Mesh, String>) {
        match result {
            Ok(mesh) => {
                if let Some(view) = &mut self.game_view {
                    view.load_asset(path.clone(), mesh.clone());
                }
                self.log(format!("Loaded {}", path.display()));
                self.scene_view.load_asset(path, mesh);
            }
            Err(error) => self.log(error),
        }
    }

    fn open_asset(&mut self, path: PathBuf, context: egui::Context) {
        if self.topic >= Topic::Console {
            let (send, receive) = mpsc::channel();
            self.load = Some(receive);
            self.log(format!("Loading {}", path.display()));
            std::thread::spawn(move || {
                let result = import_mesh(&path);
                let _ = send.send((path, result));
                context.request_repaint();
            });
        } else {
            let result = import_mesh(&path);
            self.install_mesh(path, result);
        }
    }

    fn assign_asset(&mut self, path: PathBuf, context: egui::Context) {
        let before = self.scene.clone();
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("Model");
        let entity = if let Some(entity) = self.selected.and_then(|id| self.scene.get_mut(id)) {
            entity
        } else {
            let id = self.scene.add(Entity::new(name, Vec3::ZERO, [1.; 3]));
            self.selected = Some(id);
            self.scene.get_mut(id).unwrap()
        };
        entity.asset = Some(path.clone());
        self.remember(before);
        self.open_asset(path, context);
    }
}

impl TabViewer for State {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::unique(tab.title())
    }

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        tab.title().into()
    }

    fn is_closeable(&self, _tab: &Tab) -> bool {
        false
    }

    fn scroll_bars(&self, _tab: &Tab) -> [bool; 2] {
        // Each list owns its scroll area. Scene and Game use the tab's bounded rectangle.
        [false, false]
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        match tab {
            Tab::Scene => self.viewport(ui, false),
            Tab::Game => self.viewport(ui, true),
            Tab::Hierarchy => self.hierarchy(ui),
            Tab::Inspector => self.inspector(ui),
            Tab::Project => self.project(ui),
            Tab::Console => {
                ui.text_edit_singleline(&mut self.filter);
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &self.status {
                            if line.contains(&self.filter) {
                                ui.monospace(line);
                            }
                        }
                    });
            }
        }
    }
}

impl State {
    fn hierarchy(&mut self, ui: &mut egui::Ui) {
        if self.topic < Topic::SceneGraph {
            return;
        }
        let mut reparent = None;
        ui.add_enabled_ui(self.playing.is_none(), |ui| {
            if self.topic >= Topic::Hierarchy {
                ui.horizontal(|ui| {
                    if ui.button("Add cube").clicked() {
                        self.remember(self.scene.clone());
                        self.selected = Some(self.scene.add(Entity::new(
                            "Cube",
                            Vec3::ZERO,
                            [0.8, 0.8, 0.85],
                        )));
                    }
                    if let Some(id) = self.selected {
                        if ui.button("Delete").clicked() {
                            self.remember(self.scene.clone());
                            self.scene.remove(id);
                            self.selected = None;
                        }
                        let root = ui.button("Make root");
                        if root.clicked() {
                            reparent = Some((id, None));
                        }
                        if let Some(child) = root.dnd_release_payload::<usize>() {
                            reparent = Some((*child, None));
                        }
                    }
                });
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (id, entity) in self
                    .scene
                    .live()
                    .filter(|(_, entity)| entity.parent.is_none())
                {
                    if self.topic == Topic::SceneGraph {
                        if ui
                            .selectable_label(self.selected == Some(id), &entity.name)
                            .clicked()
                        {
                            self.selected = Some(id);
                        }
                    } else {
                        node(ui, &self.scene, id, &mut self.selected, &mut reparent);
                    }
                }
            });
        });
        if let Some((id, parent)) = reparent {
            self.remember(self.scene.clone());
            self.scene.reparent(id, parent);
        }
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.selected else { return };
        if let Some(world) = self.scene.world(id) {
            ui.monospace(format!("World: {:.2}", world.transform_point3(Vec3::ZERO)));
        }
        if self.topic < Topic::Inspector {
            return;
        }
        let before = self.scene.clone();
        let Some(entity) = self.scene.get_mut(id) else {
            return;
        };
        let mut edited = false;
        ui.add_enabled_ui(self.playing.is_none(), |ui| {
            edited = entity.inspect(ui);
        });
        if edited && self.edit_start.is_none() {
            self.edit_start = Some(before);
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            if let Some(before) = self.edit_start.take() {
                self.remember(before);
            }
        }
        if self.topic >= Topic::DragDrop && self.playing.is_none() {
            let response = ui.label("Drop a model here");
            if let Some(path) = response.dnd_release_payload::<PathBuf>() {
                self.assign_asset((*path).clone(), ui.ctx().clone());
            }
        }
    }

    fn project(&mut self, ui: &mut egui::Ui) {
        if self.topic < Topic::Assets {
            return;
        }
        ui.horizontal(|ui| {
            if ui.button("Choose folder").clicked() {
                if let Some(directory) = rfd::FileDialog::new().pick_folder() {
                    self.open_asset_dir(directory, ui.ctx().clone());
                }
            }
            if ui.button("Up").clicked() {
                if let Some(parent) = self.asset_root.as_deref().and_then(Path::parent) {
                    self.open_asset_dir(parent.to_owned(), ui.ctx().clone());
                }
            }
            ui.checkbox(&mut self.asset_grid, "Grid");
        });
        let mut open = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            let mut items = |ui: &mut egui::Ui| {
                for path in &self.assets {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let label = if path.is_dir() {
                        format!("[{name}]")
                    } else {
                        name.to_string()
                    };
                    let response =
                        ui.add(egui::Button::new(label).sense(egui::Sense::click_and_drag()));
                    if self.topic >= Topic::DragDrop && path.is_file() {
                        response.dnd_set_drag_payload(path.clone());
                    }
                    if response.double_clicked() {
                        open = Some(path.clone());
                    }
                }
            };
            if self.asset_grid {
                ui.horizontal_wrapped(items);
            } else {
                items(ui);
            }
        });
        if let Some(path) = open {
            if path.is_dir() {
                self.open_asset_dir(path, ui.ctx().clone());
            } else if self.playing.is_none() {
                self.assign_asset(path, ui.ctx().clone());
            }
        }
    }

    fn viewport(&mut self, ui: &mut egui::Ui, game: bool) {
        if self.topic == Topic::Docking {
            return;
        }
        let (instances, assets) = self.instances(game);
        let view = if game {
            let Some(view) = &mut self.game_view else {
                return;
            };
            view
        } else {
            &mut self.scene_view
        };
        let mut uniform = Uniform::new(Mat4::IDENTITY, [0.75; 3], 3, Vec3::ZERO);
        uniform.material[3] = 4.;
        uniform.surface[0] = 0.55;
        let swarm = self.swarm.as_ref().filter(|_| self.show_instances);
        let (response, matrix) = view.show_batches(ui, uniform, &instances, &assets, !game, swarm);
        if game || self.playing.is_some() {
            return;
        }
        if self.topic >= Topic::DragDrop {
            if let Some(path) = response.dnd_release_payload::<PathBuf>() {
                self.assign_asset((*path).clone(), ui.ctx().clone());
            }
        }
        if self.topic >= Topic::Picking && response.clicked() {
            if let Some(pointer) = response.interact_pointer_pos() {
                let (origin, direction) = viewport::ray(response.rect, pointer, matrix);
                self.selected = pick(&self.scene, origin, direction);
            }
        }
        if self.topic >= Topic::Gizmo {
            self.gizmo(ui, &response, matrix);
        }
    }

    fn instances(&self, game: bool) -> (Vec<Instance>, BTreeMap<PathBuf, Vec<Instance>>) {
        let mut instances = Vec::new();
        let mut assets: BTreeMap<PathBuf, Vec<Instance>> = BTreeMap::new();
        for (id, entity) in self.scene.live() {
            let Some(world) = self.scene.world(id) else {
                continue;
            };
            let (scale, rotation, position) = world.to_scale_rotation_translation();
            let color = if !game && self.selected == Some(id) {
                [1., 0.74, 0.28]
            } else {
                entity.color
            };
            let mut instance = Instance::new(position, scale.x, [color[0], color[1], color[2], 1.]);
            instance.rotation = rotation.to_array();
            if let Some(path) = entity
                .asset
                .as_ref()
                .filter(|path| self.scene_view.has_asset(path))
            {
                assets.entry(path.clone()).or_default().push(instance);
            } else {
                instances.push(instance);
            }
        }
        (instances, assets)
    }

    fn gizmo(&mut self, ui: &mut egui::Ui, canvas: &egui::Response, matrix: Mat4) {
        let Some(id) = self.selected else { return };
        let Some(world) = self.scene.world(id) else {
            return;
        };
        let world_position = world.transform_point3(Vec3::ZERO);
        let Some(origin) = viewport::project(canvas.rect, matrix, world_position) else {
            return;
        };
        let axes = [
            (Vec3::X, egui::Color32::LIGHT_RED),
            (Vec3::Y, egui::Color32::LIGHT_GREEN),
            (Vec3::Z, egui::Color32::LIGHT_BLUE),
        ];
        for (axis, (direction, color)) in axes.into_iter().enumerate() {
            let Some(end) =
                viewport::project(canvas.rect, matrix, world_position + direction * 0.8)
            else {
                continue;
            };
            let paint = ui.painter().with_clip_rect(canvas.rect);
            paint.line_segment([origin, end], (2.0, color));
            paint.circle_filled(end, 5.0, color);
            let hit =
                egui::Rect::from_center_size(end, egui::vec2(15., 15.)).intersect(canvas.rect);
            if !hit.is_positive() {
                continue;
            }
            let response = ui.interact(hit, canvas.id.with(("gizmo", axis)), egui::Sense::drag());
            if response.drag_started() {
                self.axis = axis;
                self.edit_start = Some(self.scene.clone());
            }
            if response.dragged() && self.axis == axis {
                let screen_axis = end - origin;
                let delta =
                    response.drag_delta().dot(screen_axis) / screen_axis.length_sq().max(1.) * 0.8;
                let parent_inverse = self
                    .scene
                    .get(id)
                    .and_then(|entity| entity.parent)
                    .and_then(|parent| self.scene.world(parent))
                    .map_or(Mat4::IDENTITY, |matrix| matrix.inverse());
                if let Some(entity) = self.scene.get_mut(id) {
                    match self.tool {
                        Tool::Move => {
                            entity.position += parent_inverse.transform_vector3(direction * delta)
                        }
                        Tool::Rotate => entity.angle += delta,
                        Tool::Scale => entity.scale = (entity.scale + delta).clamp(0.05, 10.0),
                    }
                }
            }
            if response.drag_stopped() {
                if let Some(before) = self.edit_start.take() {
                    self.remember(before);
                }
            }
        }
    }
}
