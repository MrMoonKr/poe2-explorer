//! Runs inside ggpk-explorer so the lesson uses exactly the viewer's parsers and GPU passes.
use super::{cross, dot, mix, norm, Camera, Materials, MeshData, MeshPreview, MeshPreviewState};
use crate::{
    dat::relational::FileSource,
    data_export::source::GameFiles,
    parsers::{model, utils::decode_text_lossy},
};
use eframe::egui;
use std::sync::Arc;
#[path = "poe_bounce.rs"]
mod bounce;

const HIDEOUT: &str = "metadata/terrain/hideouts/beaconofsalvation/decoration.hideout";
const LEVEL: &str = "metadata/terrain/gallows/act1/1_11/graphs/huntinggroundse_n.dgr";

struct World {
    scene: crate::ui::hideout_viewer::Hideout,
    materials: Materials,
    use_area: bool,
    state: MeshPreviewState,
}
impl World {
    fn load(files: &GameFiles, path: &str) -> Result<Self, String> {
        use crate::ui::hideout_viewer::{Files, Hideout};
        let reader = files.reader.as_deref();
        let steam = files.steam.as_ref();
        let one = |p: &str| files.fetch(p);
        let many = |paths: &[String]| {
            crate::bundles::extract::extract_many(paths, &files.index, reader, steam)
        };
        let schema = std::fs::read_to_string(
            crate::settings::AppSettings::get_app_data_dir().join("schema.min.json"),
        )
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
        let source = Files {
            one: &one,
            many: &many,
            schema: schema.as_ref(),
        };
        let scene = if path.ends_with(".dgr") {
            Hideout::level(path, &source)
        } else {
            Hideout::load(path, &source)
        };
        let ground = scene
            .ground
            .as_ref()
            .ok_or_else(|| format!("{path} {:?}", scene.left_out))?;
        let mut wanted: Vec<String> = ground.materials.iter().flatten().cloned().collect();
        wanted.extend(
            scene
                .ground_sets
                .iter()
                .chain(&scene.doodads)
                .flat_map(|set| set.mesh.materials.iter().flatten().cloned()),
        );
        wanted.extend(scene.decals.iter().map(|d| d.material.clone()));
        wanted.sort();
        wanted.dedup();
        let materials =
            crate::ui::content_view::fetch_mesh_textures(reader, &files.index, steam, &Default::default(), wanted)
                .into_iter()
                .map(|(p, m)| (p, m.map(Arc::new)))
                .collect::<Materials>();
        println!(
            "{} rooms · {} batches · {} materials · {} decals",
            scene.rooms.len().max(usize::from(scene.room.is_some())),
            scene.ground_sets.len() + scene.doodads.len(),
            materials.len(),
            scene.decals.len()
        );
        Ok(Self {
            scene,
            materials,
            use_area: true,
            state: MeshPreviewState::looking_down(),
        })
    }
    fn show(&mut self, ui: &mut egui::Ui) {
        let scene = &self.scene;
        let placed = scene
            .ground_sets
            .iter()
            .chain(&scene.doodads)
            .map(|set| super::Placed {
                mesh: &set.mesh,
                at: &set.placed,
            })
            .collect::<Vec<_>>();
        let copies: usize = placed.iter().map(|p| p.at.len()).sum();
        ui.label(format!(
            "{} · {} rooms · {} meshes · {} instances · {} decals",
            scene.name,
            scene.rooms.len().max(usize::from(scene.room.is_some())),
            placed.len(),
            copies,
            scene.decals.len()
        ));
        if let Some(l) = &scene.lighting {
            ui.checkbox(&mut self.use_area, &l.path);
        }
        if !scene.left_out.is_empty() {
            ui.collapsing("제외된 리소스", |ui| {
                ui.label(scene.left_out.join("\n"));
            });
        }
        let room = super::Room {
            decals: &scene.decals,
            lighting: scene.lighting.as_ref().filter(|_| self.use_area),
        };
        MeshPreview::show_placed(
            ui,
            2,
            scene.ground.as_ref().unwrap(),
            &placed,
            None,
            &room,
            &mut self.state,
            &self.materials,
            &mut Vec::new(),
        );
    }
}

const DEFAULT: &str = "art/models/npc/marakethguards/attachments/marakethguardbuckler.fmt";
const VIEWS: &[&str] = &[
    "최종 합성",
    "UV",
    "면 법선",
    "정점 법선 보간",
    "노멀 맵 적용",
    "Albedo",
    "Gloss",
    "재질 AO",
    "N·L",
    "그림자 PCF",
    "직접 확산광",
    "직접 정반사",
    "환경광과 반사",
    "장치 깊이",
    "카메라 거리",
    "탄젠트",
    "밉 레벨 추정",
    "색 텍스처",
    "발광",
];
const LESSONS: &[&str] = include!("pages.rs");
const VIEW_KEY: &str = "poe2.graphics.mode";
pub(super) fn diagnostic(ctx: &egui::Context) -> u32 {
    ctx.data(|d| d.get_temp(egui::Id::unique(VIEW_KEY)))
        .unwrap_or_default()
}

struct Asset {
    path: String,
    mesh: MeshData,
    materials: Materials,
    bytes: usize,
    sources: Vec<(String, String)>,
}

impl Asset {
    fn load(files: &GameFiles, path: &str) -> Result<Self, String> {
        let read = |p: &str| files.fetch(p).ok_or_else(|| format!("Cannot read {p}"));
        let path = crate::ui::links::normalize(path.trim()).to_lowercase();
        if ![".fmt", ".sm", ".smd"]
            .iter()
            .any(|ext| path.ends_with(ext))
        {
            return Err("PoE2 .fmt, .sm, .smd 경로를 입력하세요.".into());
        }
        let mut sources = Vec::new();
        let skin = if path.ends_with(".sm") {
            let text = decode_text_lossy(&read(&path)?).to_string();
            let skin = crate::parsers::sm::parse(&text)?;
            sources.push((path.clone(), text));
            Some(skin)
        } else {
            None
        };
        let geometry = skin.as_ref().map_or_else(
            || path.clone(),
            |s| crate::ui::links::normalize(&s.smd_file),
        );
        let bytes = read(&geometry)?;
        let parsed = model::parse_model(&geometry, &bytes)?;
        let mut mesh = super::extract(&parsed).ok_or("No mesh")?;
        if let Some(sm) = skin {
            mesh.set_materials(
                sm.materials
                    .iter()
                    .map(|m| (m.mat_file.as_deref(), m.shape_count as usize)),
            );
        }
        if mesh.triangle_count() == 0
            || mesh
                .indices
                .iter()
                .any(|&i| i as usize >= mesh.positions.len())
        {
            return Err(format!("Invalid triangle indices in {geometry}"));
        }
        let mut paths = mesh.materials.iter().flatten().cloned().collect::<Vec<_>>();
        paths.sort();
        paths.dedup();
        for mat in &paths {
            if let Ok(raw) = read(mat) {
                sources.push((mat.clone(), decode_text_lossy(&raw).to_string()));
            }
        }
        let materials = crate::ui::content_view::fetch_mesh_textures(
            files.reader.as_deref(),
            &files.index,
            files.steam.as_ref(),
            &Default::default(),
            paths,
        )
        .into_iter()
        .map(|(k, v)| (k, v.map(Arc::new)))
        .collect::<Materials>();
        println!(
            "{geometry}  {} B  {} vertices  {} triangles",
            bytes.len(),
            mesh.positions.len(),
            mesh.triangle_count()
        );
        for (key, m) in &materials {
            let mat = m.as_deref();
            println!(
                "{key}  colour={:?} surface={}",
                mat.and_then(|m| m.colour.as_ref())
                    .map(|t| (t.levels[0].width, t.levels[0].height)),
                mat.is_some_and(|m| m.surface.is_some())
            );
        }
        Ok(Self {
            path,
            mesh,
            materials,
            bytes: bytes.len(),
            sources,
        })
    }

    fn material(&self, tri: usize) -> Option<&super::Material> {
        let shape = self
            .mesh
            .shapes
            .iter()
            .position(|(_, s, c)| tri >= *s && tri < s + c)?;
        self.materials
            .get(self.mesh.materials.get(shape)?.as_ref()?)?
            .as_deref()
    }
    fn indices(&self, tri: usize) -> [usize; 3] {
        [0, 1, 2].map(|i| self.mesh.indices[3 * tri + i] as usize)
    }
    fn vertices(&self, tri: usize) -> [[f32; 3]; 3] {
        self.indices(tri).map(|i| self.mesh.positions[i])
    }
    fn uv(&self, tri: usize, w: [f32; 3]) -> [f32; 2] {
        mix(
            self.indices(tri)
                .map(|i| self.mesh.uvs.get(i).copied().unwrap_or_default()),
            w,
        )
    }
    fn colour(&self, tri: usize, w: [f32; 3]) -> Option<[f32; 4]> {
        let [u, v] = self.uv(tri, w);
        Some(self.material(tri)?.colour.as_ref()?.levels[0].sample(u, v))
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] - b[i])
}
#[derive(Clone, Copy)]
struct Pick {
    tri: usize,
    w: [f32; 3],
    screen: [f32; 3],
    depth: f32,
}
impl Pick {
    fn center(tri: usize) -> Self {
        Self {
            tri,
            w: [1. / 3.; 3],
            screen: [1. / 3.; 3],
            depth: 0.,
        }
    }
}

// A CPU reference for the rasterizer, using the preview's actual camera and screen coordinates.
fn pick(asset: &Asset, cam: &Camera, p: egui::Pos2, shape: Option<usize>) -> Option<Pick> {
    let mesh = &asset.mesh;
    let projected: Vec<_> = mesh.positions.iter().map(|&pos| cam.project(pos)).collect();
    let (start, count) = shape
        .and_then(|i| mesh.shapes.get(i))
        .map_or((0, mesh.triangle_count()), |(_, s, c)| (*s, *c));
    let mut best = None;
    let mut nearest = f32::INFINITY;
    for tri in start..(start + count).min(mesh.triangle_count()) {
        let [Some((a, za)), Some((b, zb)), Some((c, zc))] =
            asset.indices(tri).map(|i| projected[i])
        else {
            continue;
        };
        let det = |v: egui::Vec2, u: egui::Vec2| v.x * u.y - v.y * u.x;
        let area = det(b - a, c - a);
        if area.abs() < 1e-7 {
            continue;
        }
        let screen = [
            det(b - p, c - p) / area,
            det(c - p, a - p) / area,
            det(a - p, b - p) / area,
        ];
        if screen.iter().any(|v| *v < 0.) {
            continue;
        }
        let q = [screen[0] / za, screen[1] / zb, screen[2] / zc];
        let depth = 1. / q.iter().sum::<f32>();
        if depth >= nearest || asset.material(tri).is_some_and(|m| m.hidden) {
            continue;
        }
        nearest = depth;
        best = Some(Pick {
            tri,
            w: q.map(|v| v * depth),
            screen,
            depth,
        });
    }
    best
}

pub(super) fn record_camera(ctx: &egui::Context, cam: &Camera, rect: egui::Rect) {
    ctx.data_mut(|d| {
        if d.get_temp::<u32>(egui::Id::unique(VIEW_KEY)).is_some() {
            d.insert_temp(egui::Id::unique("lab.camera"), (*cam, rect));
        }
    });
}

fn section(n: usize, heading: &str) -> &'static str {
    LESSONS[n - 1].split_once(heading).map_or("", |(_, tail)| {
        tail.split("\n## ").next().unwrap_or("").trim()
    })
}

fn preset(n: usize) -> usize {
    match n {
        3 | 25 | 34 | 48 | 49 | 50 => 16,
        4..=6 | 29 | 35 | 38 => 17,
        9 | 18 | 21 | 23 | 24 | 30..=33 | 47 => 1,
        10 | 11 | 17 => 3,
        12 | 14 | 56..=60 => 8,
        13 => 2,
        16 | 41 | 42 | 45 | 46 => 14,
        26 | 43 | 44 | 71 | 74 | 77 | 85 => 13,
        51 => 15,
        52 => 4,
        53 | 61 => 6,
        55 | 64 | 93..=97 => 12,
        62 | 63 => 11,
        65..=69 => 9,
        70 => 7,
        73 | 87..=92 => 10,
        76 => 18,
        _ => 0,
    }
}

struct Lab {
    world: Option<World>,
    loading: Option<std::sync::mpsc::Receiver<Result<World, String>>>,
    rays: u32,
    estimate: String,
    files: GameFiles,
    asset: Asset,
    path: String,
    error: String,
    lesson: usize,
    mode: usize,
    state: MeshPreviewState,
    outline: bool,
    sample: Pick,
    source: Option<usize>,
    shaders: Vec<(String, String)>,
    query: String,
}

impl Lab {
    fn select(&mut self, n: usize) {
        self.lesson = n;
        self.mode = preset(n);
        self.estimate.clear();
        self.source = None;
        self.state.wireframe = matches!(n, 8 | 19..=22 | 47);
        self.state.lit = true;
        self.state.gpu = true;
        self.state.textured = true;
        self.state.timings = matches!(n, 2 | 7 | 19 | 73..=86 | 100);
        if let Some(world) = &mut self.world {
            world.state.gpu = true;
            world.state.lit = true;
            world.state.textured = true;
            world.state.wireframe = false;
            world.state.timings = self.state.timings;
        }
    }
    fn bounce_panel(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        if self.world.is_none() {
            self.inspect(ui);
            ui.separator();
            ui.strong("선택 지점 · 1회 확산 반사");
            ui.horizontal(|ui| {
                for count in [64, 256, 1024] {
                    ui.selectable_value(&mut self.rays, count, count.to_string());
                }
                if ui.button("광선 추적").clicked() {
                    if let Some(gpu) = frame.wgpu_render_state() {
                        let light =
                            super::look(self.state.light[0], self.state.light[1], true).map(|v| -v);
                        self.estimate = match bounce::estimate(
                            &gpu.device,
                            &gpu.queue,
                            &self.asset,
                            self.sample,
                            light,
                            self.rays,
                        ) {
                            Ok(v) => format!(
                                "Triangle {} · {} rays\nRGB {:.5?} · hit {:.1}%",
                                self.sample.tri,
                                self.rays,
                                &v[..3],
                                100. * v[3]
                            ),
                            Err(e) => e,
                        };
                    }
                }
            });
            ui.label("−Z가 위인 모델과 회색 바닥에 단위 방향광을 비춥니다. 결과는 버튼을 누른 시점의 추정값이며 화면 합성에는 사용하지 않습니다.");
            ui.monospace(&self.estimate);
        } else {
            ui.label("지역에서는 GPU를 켜고 .env 조명과 스튜디오 조명을 비교하세요. 삼각형 검사는 개별 모델에서 지원합니다.");
        }
    }
    fn inspect(&mut self, ui: &mut egui::Ui) {
        let a = &self.asset;
        ui.label(format!(
            "{} B   ·   {} shapes   ·   {} materials",
            a.bytes,
            a.mesh.shapes.len(),
            a.materials.len()
        ));
        ui.label("모델을 클릭하면 CPU에서 같은 시점으로 삼각형을 찾습니다. 알파 컷아웃과 뒷면 컬링은 생략합니다.");
        ui.checkbox(&mut self.outline, "선택한 면 표시 · 가려진 면도 표시");
        let mut t = self.sample.tri;
        if ui
            .add(egui::Slider::new(&mut t, 0..=a.mesh.triangle_count() - 1).text("Triangle"))
            .changed()
        {
            self.sample = Pick::center(t);
            self.estimate.clear();
        }
        let pick = self.sample;
        if let Some((i, (name, _, _))) = a
            .mesh
            .shapes
            .iter()
            .enumerate()
            .find(|(_, (_, first, count))| t >= *first && t < first + count)
        {
            ui.label(format!("Shape {i} · {name}"));
            if let Some(Some(path)) = a.mesh.materials.get(i) {
                ui.label(path);
            }
        }
        let ids = a.indices(t);
        ui.monospace(format!("index[{}..{}] = {ids:?}", 3 * t, 3 * t + 3));
        let [p, q, r] = a.vertices(t);
        let face = cross(sub(q, p), sub(r, p));
        ui.monospace(format!(
            "area {:.5}   N {:.3?}",
            dot(face, face).sqrt() * 0.5,
            norm(face)
        ));
        for i in ids {
            ui.monospace(format!("v{i}  {:.3?}", a.mesh.positions[i]));
            ui.monospace(format!(
                "UV {:.4?}  N {:.3?}",
                a.mesh.uvs.get(i).copied().unwrap_or_default(),
                a.mesh.normals.get(i).copied().unwrap_or_default()
            ));
        }
        if pick.depth > 0. {
            ui.monospace(format!(
                "view z {:.4}\nscreen λ {:.4?}\naffine UV {:.5?}",
                pick.depth,
                pick.screen,
                a.uv(t, pick.screen)
            ));
        } else {
            ui.label("삼각형 중심을 선택했습니다.");
        }
        ui.monospace(format!(
            "weights {:.4?}\nUV {:.5?}",
            pick.w,
            a.uv(t, pick.w)
        ));
        if let Some(texel) = a.colour(t, pick.w) {
            ui.monospace(format!("LOD 0 RGBA8 {:.1?}", texel));
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.), egui::Sense::hover());
            ui.painter().rect_filled(
                rect,
                3.,
                egui::Color32::from_rgb(texel[0] as u8, texel[1] as u8, texel[2] as u8),
            );
        }
        ui.label("LOD 0은 저장된 채널을 CPU로 보간합니다. GPU의 sRGB 디코딩과 밉 선택, 화면 톤매핑은 별도 단계입니다.");
    }
}

impl eframe::App for Lab {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if let Some(rx) = &self.loading {
            use std::sync::mpsc::TryRecvError;
            match rx.try_recv() {
                Ok(result) => {
                    self.loading = None;
                    match result {
                        Ok(world) => {
                            self.world = Some(world);
                            self.select(self.lesson);
                            self.source = None;
                            self.error.clear();
                        }
                        Err(error) => self.error = error,
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.loading = None;
                    self.error = "지역 로더가 종료되었습니다.".into();
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        egui::Panel::left("lab")
            .default_size(385.)
            .resizable(true)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut n = self.lesson;
                    egui::ComboBox::from_id_salt("lesson")
                        .selected_text(LESSONS[n - 1].lines().next().unwrap())
                        .show_ui(ui, |ui| {
                            for (i, page) in LESSONS.iter().enumerate() {
                                ui.selectable_value(&mut n, i + 1, page.lines().next().unwrap());
                            }
                        });
                    ui.horizontal(|ui| {
                        if ui.button("◀ 이전").clicked() {
                            n = n.saturating_sub(1).max(1);
                        }
                        if ui.button("다음 ▶").clicked() {
                            n = (n + 1).min(LESSONS.len());
                        }
                        if ui.button("초기화").clicked() {
                            self.state = MeshPreviewState::default();
                            if let Some(w) = &mut self.world {
                                w.state = MeshPreviewState::looking_down();
                            }
                            self.select(n);
                        }
                    });
                    if n != self.lesson {
                        self.select(n);
                    }
                    ui.separator();
                    ui.strong("관찰 과제");
                    ui.label(section(n, "## 장면 실험"));
                    ui.separator();
                    ui.collapsing("원리와 판정 기준", |ui| {
                        ui.label(section(n, "## 원리와 판정 기준"));
                    });
                    ui.label("PoE2 가상 경로 · .fmt / .sm / .smd");
                    ui.text_edit_singleline(&mut self.path);
                    ui.horizontal(|ui| {
                        if ui.button("방패").clicked() {
                            self.path = DEFAULT.into();
                        }
                        if ui.button("대검").clicked() {
                            self.path =
                                "art/models/items/weapons/twohandweapons/misc/goddess2hsword.fmt"
                                    .into();
                        }
                        if ui
                            .add_enabled(self.loading.is_none(), egui::Button::new("열기"))
                            .clicked()
                        {
                            match Asset::load(&self.files, &self.path) {
                                Ok(a) => {
                                    self.world = None;
                                    self.estimate.clear();
                                    self.asset = a;
                                    self.sample = Pick::center(0);
                                    self.state = MeshPreviewState::default();
                                    self.source = None;
                                    self.error.clear();
                                    self.select(n);
                                }
                                Err(e) => self.error = e,
                            }
                        }
                    });
                    if self.loading.is_some() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("지역 파일과 재질을 읽는 중입니다.");
                        });
                    } else {
                        ui.horizontal(|ui| {
                            for (title, path) in
                                [("은신처 로드", HIDEOUT), ("Act 1 레벨 로드", LEVEL)]
                            {
                                if ui.button(title).clicked() {
                                    self.source = None;
                                    self.world = None;
                                    let files = GameFiles::new(
                                        self.files.reader.clone(),
                                        self.files.index.clone(),
                                        self.files.steam.clone(),
                                        None,
                                    );
                                    let (tx, rx) = std::sync::mpsc::channel();
                                    let ctx = ui.ctx().clone();
                                    self.loading = Some(rx);
                                    std::thread::spawn(move || {
                                        let _ = tx.send(World::load(&files, path));
                                        ctx.request_repaint();
                                    });
                                }
                            }
                            if self.world.is_some() && ui.button("모델로").clicked() {
                                self.world = None;
                                self.source = None;
                            }
                        });
                    }
                    if !self.error.is_empty() {
                        ui.colored_label(egui::Color32::LIGHT_RED, &self.error);
                    }
                    ui.separator();
                    ui.strong("GPU 출력 · Shift + 드래그로 광원 이동");
                    ui.horizontal_wrapped(|ui| {
                        for (i, label) in VIEWS.iter().enumerate() {
                            if ui.selectable_value(&mut self.mode, i, *label).clicked() {
                                self.state.lit = true;
                                self.state.gpu = true;
                                self.state.textured = true;
                                self.state.wireframe = false;
                                if let Some(w) = &mut self.world {
                                    w.state.gpu = true;
                                    w.state.lit = true;
                                    w.state.textured = true;
                                    w.state.wireframe = false;
                                }
                            }
                        }
                    });
                    if self.world.is_none() && (!self.state.gpu || !self.state.lit) {
                        ui.label("중간 출력은 GPU와 Lit을 켜야 표시됩니다.");
                    }
                    ui.separator();
                    self.bounce_panel(ui, frame);
                    ui.separator();
                    ui.strong("설치본 원문과 Explorer 셰이더");
                    ui.label("파일 이름 검색 · 예: lighting.ffx");
                    ui.text_edit_singleline(&mut self.query);
                    let query = self.query.to_lowercase();
                    for (i, (path, _)) in self.asset.sources.iter().chain(&self.shaders).enumerate()
                    {
                        if path.to_lowercase().contains(&query)
                            && ui.selectable_label(self.source == Some(i), path).clicked()
                        {
                            self.source = Some(i);
                        }
                    }
                });
            });
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::unique(VIEW_KEY), self.mode as u32));
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(i) = self.source {
                if ui.button("← 모델로 돌아가기").clicked() {
                    self.source = None;
                }
                if let Some((name, code)) = self.asset.sources.iter().chain(&self.shaders).nth(i) {
                    ui.heading(name);
                    egui::ScrollArea::both().id_salt(i).show(ui, |ui| {
                        ui.monospace(code);
                    });
                }
                return;
            }
            if let Some(world) = &mut self.world {
                world.show(ui);
                return;
            }
            ui.label(&self.asset.path);
            MeshPreview::show(
                ui,
                1,
                &self.asset.mesh,
                &mut self.state,
                &self.asset.materials,
                &mut Vec::new(),
            );
            let clicked = ui.input(|i| {
                i.pointer
                    .primary_clicked()
                    .then(|| i.pointer.interact_pos())
                    .flatten()
            });
            let camera = ui
                .ctx()
                .data(|d| d.get_temp::<(Camera, egui::Rect)>(egui::Id::unique("lab.camera")));
            if let Some((cam, rect)) = camera {
                if let Some(p) = clicked.filter(|p| rect.contains(*p)) {
                    if let Some(hit) = pick(&self.asset, &cam, p, self.state.shape) {
                        self.sample = hit;
                        self.estimate.clear();
                        ui.ctx().request_repaint();
                    }
                }
                if self.outline {
                    let vertices = self.asset.vertices(self.sample.tri);
                    if let [Some((a, _)), Some((b, _)), Some((c, _))] =
                        vertices.map(|p| cam.project(p))
                    {
                        let painter = ui.painter_at(rect);
                        let colour = egui::Color32::from_rgb(255, 197, 55);
                        painter.add(egui::Shape::closed_line(
                            vec![a, b, c],
                            egui::Stroke::new(1.5, colour),
                        ));
                        if let Some((point, _)) = cam.project(mix(vertices, self.sample.w)) {
                            painter.circle_filled(point, 3.5, colour);
                        }
                    }
                }
            }
        });
    }
}

pub(crate) fn run(args: &[String]) -> Result<(), String> {
    let n = args
        .first()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| (1..=100).contains(n))
        .ok_or("graphics-lab 001..100 [model path] [--verify]")?;
    let files = crate::cli::lab_files()?;
    let asset = Asset::load(
        &files,
        args.get(1)
            .filter(|a| !a.starts_with("--"))
            .map_or(DEFAULT, String::as_str),
    )?;
    let mut shaders: Vec<(String, String)> = vec![
        (
            "Explorer/poe_bounce.wgsl".into(),
            include_str!("poe_bounce.wgsl").into(),
        ),
        (
            "Explorer/present.wgsl".into(),
            include_str!("../../src/render/shaders/present.wgsl").into(),
        ),
        (
            "Explorer/bloom.wgsl".into(),
            include_str!("../../src/render/shaders/bloom.wgsl").into(),
        ),
        (
            "Explorer/frame.wgsl".into(),
            include_str!("../../src/render/shaders/frame.wgsl").into(),
        ),
        (
            "Explorer/material.wgsl".into(),
            include_str!("../../src/render/shaders/material.wgsl").into(),
        ),
        (
            "Explorer/skin.wgsl".into(),
            include_str!("../../src/render/shaders/skin.wgsl").into(),
        ),
        (
            "Explorer/occlusion.wgsl".into(),
            include_str!("../../src/render/shaders/occlusion.wgsl").into(),
        ),
        (
            "Explorer/scene_light.wgsl".into(),
            include_str!("../../src/render/shaders/scene_light.wgsl").into(),
        ),
        (
            "Explorer/particle_sim.wgsl".into(),
            include_str!("../../src/render/shaders/particle_sim.wgsl").into(),
        ),
        (
            "Explorer/mesh.wgsl".into(),
            include_str!("../../src/render/shaders/mesh.wgsl").into(),
        ),
        (
            "Explorer/lighting.wgsl".into(),
            include_str!("../../src/render/shaders/lighting.wgsl").into(),
        ),
        (
            "Explorer/shadow_lookup.wgsl".into(),
            include_str!("../../src/render/shaders/shadow_lookup.wgsl").into(),
        ),
    ];
    let mut names = files
        .index
        .files
        .values()
        .filter(|f| {
            f.path.starts_with("shaders/")
                && (f.path.ends_with(".hlsl") || f.path.ends_with(".ffx"))
        })
        .map(|f| f.path.as_str())
        .collect::<Vec<_>>();
    names.sort();
    for name in names {
        if let Some(bytes) = files.fetch(name) {
            shaders.push((name.into(), decode_text_lossy(&bytes).to_string()));
        }
    }
    println!("{} shader sources", shaders.len());
    if args.iter().any(|a| a == "--verify") {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
        let center = [0, 1, 2].map(|i| (asset.mesh.min[i] + asset.mesh.max[i]) * 0.5);
        let radius = (0..3)
            .map(|i| asset.mesh.max[i] - asset.mesh.min[i])
            .fold(0.0_f32, f32::max)
            * 0.5;
        let cam = Camera::orbit(&Default::default(), true, center, 2.6 * radius, rect);
        let hit = (1..20)
            .flat_map(|i| (1..20).map(move |j| egui::pos2(i as f32 * 40., j as f32 * 30.)))
            .find_map(|p| pick(&asset, &cam, p, None))
            .ok_or("No visible triangles")?;
        println!(
            "Triangle {} UV {:?} RGBA {:?}",
            hit.tri,
            asset.uv(hit.tri, hit.w),
            asset.colour(hit.tri, hit.w)
        );
        if asset.colour(hit.tri, hit.w).is_none()
            || !shaders
                .iter()
                .any(|(p, _)| p == "shaders/globalillumination.hlsl")
        {
            return Err("Missing texture or shaders".into());
        }
        let adapter = pollster::block_on(
            eframe::wgpu::Instance::default().request_adapter(&Default::default()),
        )
        .map_err(|e| e.to_string())?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
            .map_err(|e| e.to_string())?;
        for count in [64, 256, 1024] {
            let estimate = bounce::estimate(&device, &queue, &asset, hit, [0., 0., -1.], count)?;
            println!("{count} rays {estimate:?}");
            if estimate
                .iter()
                .any(|v| !v.is_finite() || !(0.0..=1.001).contains(v))
            {
                return Err("Invalid bounce result".into());
            }
        }
        if args.iter().any(|a| a == "--level") {
            World::load(&files, LEVEL)?;
        }
        if args.iter().any(|a| a == "--world") {
            World::load(&files, HIDEOUT)?;
        }
        return Ok(());
    }
    let opts = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default().with_inner_size([1480., 920.]),
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(
                eframe::egui_wgpu::WgpuSetupCreateNew {
                    device_descriptor: Arc::new(|a| eframe::wgpu::DeviceDescriptor {
                        required_features: crate::render::device_features(a),
                        required_limits: crate::render::device_limits(a),
                        ..Default::default()
                    }),
                    ..eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle()
                },
            ),
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native(
        "PoE2 · Graphics Lab",
        opts,
        Box::new(move |cc| {
            crate::ui::configure_cjk_fonts(&cc.egui_ctx);
            super::install_wgpu(cc.wgpu_render_state.as_ref().unwrap(), &cc.egui_ctx);
            let mut app = Lab {
                world: None,
                loading: None,
                rays: 256,
                estimate: String::new(),
                files,
                path: asset.path.clone(),
                asset,
                lesson: n,
                mode: 0,
                state: Default::default(),
                outline: true,
                sample: Pick::center(0),
                source: None,
                shaders,
                query: String::new(),
                error: String::new(),
            };
            app.select(n);
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
pub(super) fn buckler_scene() -> super::gpu::Scene {
    use super::gpu;
    let files = crate::cli::lab_files().unwrap();
    let asset = Asset::load(&files, DEFAULT).unwrap();
    let mesh = &asset.mesh;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(512., 512.));
    let centre = [0, 1, 2].map(|i| (mesh.min[i] + mesh.max[i]) * 0.5);
    let radius = sub(mesh.max, mesh.min).into_iter().fold(0.0_f32, f32::max) * 0.5;
    let cam = Camera::orbit(&Default::default(), true, centre, 2.6 * radius, rect);
    let draws = mesh
        .shapes
        .iter()
        .enumerate()
        .map(|(i, (_, start, count))| gpu::Draw {
            first: start * 3,
            count: count * 3,
            material: mesh
                .materials
                .get(i)
                .and_then(|m| asset.materials.get(m.as_ref()?))
                .cloned()
                .flatten(),
            tint: [1.; 3],
            darkest: 0.3,
            hidden: false,
        })
        .collect();
    let key = super::look(-0.35, 0.95, true).map(|v| -v);
    gpu::scene(
        gpu::View {
            mesh,
            positions: &mesh.positions,
            normals: &mesh.normals,
            tangents: &mesh.tangents,
            pose: 0,
            draws,
            cam: &cam,
            rect,
            lit: true,
            cull: true,
            wireframe: false,
            dark: true,
            key,
            fill: cam.right,
            up: [0., 0., -1.],
            flat_light: key,
            centre,
            target: centre,
            radius,
            reach: radius,
            floor: f32::NAN,
            step: 1.,
            z_up: true,
            line: egui::Color32::GRAY,
            effects: None,
            skinning: None,
            extras: Vec::new(),
            decals: Vec::new(),
            lighting: None,
        },
        |_| None,
    )
}

#[test]
fn each_lesson_has_an_experiment_and_a_valid_view() {
    assert_eq!(LESSONS.len(), 100);
    for (i, doc) in LESSONS.iter().enumerate() {
        assert!(doc.starts_with(&format!("# {:03} ", i + 1)));
        assert!(doc.contains("## 장면 실험") && doc.contains("## 원리와 판정 기준"));
        assert!(preset(i + 1) < VIEWS.len());
    }
}
