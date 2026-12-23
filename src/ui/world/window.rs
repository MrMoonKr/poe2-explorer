use super::{hideouts_page, levels_page, Scene};
use crate::data_export::source::GameFiles;
use crate::settings::{AppSettings, Game};
use std::sync::{mpsc, Arc};

pub fn run(game: Game, hideouts: bool) -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        wgpu_options: crate::ui::wgpu_options(),
        renderer: if super::use_wgpu() { eframe::Renderer::Wgpu } else { eframe::Renderer::Glow },
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1360., 840.])
            .with_min_inner_size([800., 540.])
            .with_icon(crate::ui::load_icon()),
        ..Default::default()
    };
    eframe::run_native(
        if hideouts {
            "GGPK Explorer - Hideouts"
        } else {
            "GGPK Explorer - Levels"
        },
        options,
        Box::new(move |cc| {
            if let Some(state) = cc.wgpu_render_state.as_ref() { crate::ui::mesh_preview::install_wgpu(state,&cc.egui_ctx); }
            crate::ui::configure_cjk_fonts(&cc.egui_ctx);
            egui_extras::install_image_loaders(&cc.egui_ctx);
            let (tx, rx) = mpsc::channel();
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Editor::load(game, hideouts));
                ctx.request_repaint();
            });
            Ok(Box::new(Window { rx, state: None }))
        }),
    )
}

struct Window {
    rx: mpsc::Receiver<Result<Editor, String>>,
    state: Option<Result<Editor, String>>,
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        if self.state.is_none() {
            self.state = match self.rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("The game loader stopped.".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
        }
        egui::CentralPanel::default().show(ui, |ui| match &mut self.state {
            Some(Ok(editor)) => editor.show(ui),
            Some(Err(error)) => {
                ui.heading("Could not load the game");
                ui.label(error.as_str());
            }
            None => {
                ui.spinner();
                ui.label("Loading game files...");
            }
        });
    }
}

struct Editor {
    game: Game,
    files: GameFiles,
    keep: std::path::PathBuf,
    scene: Scene,
    local_client: Option<std::path::PathBuf>,
    download: Option<mpsc::Receiver<Result<(), String>>>,
    schema: crate::dat::schema::Schema,
    levels: levels_page::LevelsPage,
    hideouts: hideouts_page::HideoutsPage,
}

impl Editor {
    fn load(game: Game, hideouts: bool) -> Result<Self, String> {
        let settings = AppSettings::load();
        let steam = settings.steam_path_for(game).cloned();
        let ggpk = if steam.is_some() {
            None
        } else {
            settings.ggpk_path_for(game).cloned()
        };
        if steam.is_none() && ggpk.is_none() {
            return Err("Open the game GGPK or Steam folder in Explorer first.".into());
        }
        let (reader, steam, mut index) = crate::cli::open_source(ggpk, steam, None, game)?;
        index.drop_shader_cache();
        let files = GameFiles::new(reader, Arc::new(index), steam.clone(), None);
        let version = files
            .patch()
            .unwrap_or_else(|| settings.patch_version(game).to_owned());
        let version = if version
            .split('.')
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        {
            version
        } else {
            "unknown".into()
        };
        let local_client = files
            .install_root()
            .as_deref()
            .and_then(crate::dat::exe_layout::client_binary);
        let keep = AppSettings::cache_dir(game)
            .join(levels_page::KEPT_FOLDER)
            .join(version);
        let schema = crate::cli::load_schema(settings.schema_local_path)?;
        let scene = Scene {
            schema: Some(schema.clone()),
            steam_loader: steam,
            audio_volume: 0.5,
            ..Default::default()
        };
        let mut editor = Self {
            game,
            files,
            keep,
            scene,
            local_client,
            download: None,
            schema,
            levels: Default::default(),
            hideouts: Default::default(),
        };
        if hideouts {
            editor.hideouts.open();
        } else {
            editor.levels.open();
        }
        Ok(editor)
    }

    fn offer_client(&mut self, ui: &mut egui::Ui) {
        if let Some(rx) = &self.download {
            match rx.try_recv() {
                Ok(result) => {
                    self.download = None;
                    if let Err(error) = result {
                        self.scene.last_error = Some(error);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Downloading the patch client...");
                    });
                    return;
                }
                Err(_) => {
                    self.download = None;
                    self.scene.last_error = Some("Client download stopped.".into());
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Seeded levels and multi-room hideouts need the game client.");
            let patch = self.keep.file_name().and_then(|n| n.to_str()).unwrap_or("unknown");
            if patch != "unknown" && ui.button(format!("Cache client {patch} (~82 MB)")).on_hover_text("Read the matching client from the PoE 2 patch CDN. Stored as data outside the game folder.").clicked() {
                let (tx,rx) = mpsc::channel();
                self.download = Some(rx);
                let keep = self.keep.clone();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let _ = tx.send(cache_client(&keep));
                    ctx.request_repaint();
                });
            }
        });
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        if self.local_client.is_none() && self.game.is_poe2() && !self.keep.join(CLIENT).is_file() {
            self.offer_client(ui);
        }
        let is_poe2 = self.game.is_poe2();
        let install = self.files.install_root();
        let client = install.clone().map(|path| (path, self.keep.clone()));
        let index = &self.files.index;
        let reader = &self.files.reader;
        let scene = &mut self.scene;
        let open = if self.hideouts.is_open() {
            let sources = hideouts_page::Sources {
                index,
                reader: reader.as_ref(),
                steam: self.files.steam.as_ref(),
                schema: Some(&self.schema),
                is_poe2,
                install,
                keep: self.keep.clone(),
            };
            self.hideouts.read(ui.ctx(), &sources);
            let sources = hideouts_page::Sources {
                schema: None,
                ..sources
            };
            self.hideouts
                .show(
                    ui,
                    Some(&sources),
                    &mut |ui, area, layout, decorations, editor| match layout {
                        Some(layout) => {
                            scene.show_generated_hideout(
                                ui,
                                area,
                                layout,
                                &[],
                                decorations,
                                editor,
                                client.clone(),
                                is_poe2,
                                reader.clone(),
                                index,
                            );
                        }
                        None => {
                            scene.show_level(
                                ui,
                                area,
                                &[],
                                decorations,
                                editor,
                                is_poe2,
                                reader.clone(),
                                index,
                            );
                        }
                    },
                )
                .open
        } else if self.levels.is_open() {
            let sources = levels_page::Sources {
                index,
                reader: reader.as_ref(),
                steam: self.files.steam.as_ref(),
                schema: Some(&self.schema),
                is_poe2,
                install,
                keep: self.keep.clone(),
            };
            self.levels.read(ui.ctx(), &sources);
            let sources = levels_page::Sources {
                schema: None,
                ..sources
            };
            self.levels
                .show(
                    ui,
                    Some(&sources),
                    &mut |ui, area, layout, held| match layout {
                        Some(layout) => scene.show_generated(
                            ui,
                            area,
                            layout,
                            held,
                            client.clone(),
                            is_poe2,
                            reader.clone(),
                            index,
                        ),
                        None => scene.show_level(
                            ui,
                            area,
                            held,
                            hideouts_page::HideoutDecorations::None,
                            None,
                            is_poe2,
                            reader.clone(),
                            index,
                        ),
                    },
                )
                .open
        } else {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        };
        if let Some(path) = open.or_else(|| scene.opened.take()) {
            use std::io::Write;
            let linked = std::env::args().nth(3).as_deref() == Some("--linked");
            if !linked
                || writeln!(
                    std::io::stdout(),
                    "{OPEN}{}",
                    serde_json::to_string(&path).unwrap()
                )
                .is_err()
            {
                ui.ctx().copy_text(path.clone());
                scene.last_error = Some(format!("Copied file path: {path}"));
            }
        }
        if let Some(message) = &scene.last_error {
            let mut visible = true;
            egui::Window::new("World")
                .open(&mut visible)
                .show(ui, |ui| {
                    ui.label(message);
                });
            if !visible {
                scene.last_error = None;
            }
        }
    }
}

// Only file selections travel back to Explorer. Keep log output separate from link messages.
const OPEN: &str = "GGPK_OPEN ";

pub struct Links {
    sender: mpsc::Sender<(Game, String)>,
    pub incoming: mpsc::Receiver<(Game, String)>,
}

impl Default for Links {
    fn default() -> Self {
        let (sender, incoming) = mpsc::channel();
        Self { sender, incoming }
    }
}

impl Links {
    pub fn launch(&self, mode: &str, game: Game, ctx: egui::Context) -> std::io::Result<()> {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};
        let mut child = Command::new(std::env::current_exe()?)
            .args([
                mode,
                if game.is_poe2() { "poe2" } else { "poe1" },
                "--linked",
            ])
            .stdout(Stdio::piped())
            .spawn()?;
        let tx = self.sender.clone();
        std::thread::spawn(move || {
            if let Some(output) = child.stdout.take() {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    if let Some(path) = line
                        .strip_prefix(OPEN)
                        .and_then(|s| serde_json::from_str::<String>(s).ok())
                    {
                        if tx.send((game, path)).is_ok() {
                            ctx.request_repaint();
                        }
                    } else {
                        println!("{line}");
                    }
                }
            }
            let _ = child.wait();
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a configured PoE 2 install and DAT schema"]
    fn installed_game_lists_areas_and_builds_a_hideout() {
        use super::super::hideout_viewer::{Files, Hideout};
        let editor = Editor::load(Game::Poe2, true).unwrap();
        let game = &editor.files;
        let read = crate::bundles::extract::FileByFile::new(
            &game.index,
            game.reader.as_deref(),
            game.steam.as_ref(),
        );
        let one = |path: &str| read.read(path);
        let (index, reader, steam) = (&game.index, game.reader.as_deref(), game.steam.as_ref());
        let many =
            |paths: &[String]| crate::bundles::extract::extract_many(paths, index, reader, steam);
        let areas = levels_page::read_areas(&one, &many, &editor.schema, true).unwrap();
        let hideouts = hideouts_page::read_hideouts(&one, &many, &editor.schema, true).unwrap();
        println!(
            "{} areas, {} hideouts, {} multi-room",
            areas.len(),
            hideouts.len(),
            hideouts.iter().filter(|a| a.rooms > 1).count()
        );
        assert!(areas.iter().any(|area| area.seeded()));
        let area = hideouts
            .iter()
            .find(|a| a.rooms == 1 && a.drawable())
            .unwrap();
        let files = Files {
            one: &one,
            many: &many,
            progress: None,
        };
        let built = Hideout::area(
            &area.name,
            &area.graph,
            &area.env,
            area.seeded(),
            &[],
            &files,
        );
        let triangles = built
            .scene
            .as_ref()
            .map_or(0, |scene| scene.triangle_count());
        println!("{}: {} triangles", area.name, triangles);
        assert!(triangles > 0, "{:?}", built.left_out);
    }
}

const CLIENT: &str = "client.bin";

pub(super) fn client_path(
    install: Option<&std::path::Path>,
    keep: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    install
        .and_then(crate::dat::exe_layout::client_binary)
        .or_else(|| Some(keep.join(CLIENT)).filter(|p| p.is_file()))
        .ok_or_else(|| {
            "No game client. Install the matching client or cache it above and retry.".into()
        })
}

fn cache_client(keep: &std::path::Path) -> Result<(), String> {
    let patch = keep
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Missing patch version")?;
    let cdn = crate::bundles::cdn::CdnBundleLoader::new(keep, Some(patch), Game::Poe2);
    let bytes = cdn.fetch_client().map_err(|e| e.to_string())?;
    if !bytes.starts_with(b"MZ") || crate::level_gen::client::build_of(&bytes).is_none() {
        return Err("Unexpected client file from patch CDN".into());
    }
    let temp = keep.join(format!("client-{}.tmp", std::process::id()));
    std::fs::write(&temp, bytes).map_err(|e| e.to_string())?;
    if let Err(err) = std::fs::rename(&temp, keep.join(CLIENT)) {
        let _ = std::fs::remove_file(&temp);
        if !keep.join(CLIENT).is_file() {
            return Err(err.to_string());
        }
    }
    Ok(())
}
