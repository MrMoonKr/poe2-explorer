//! The preview drawn with wgpu, from the [`Scene`] that `gpu` builds.
//! egui's prepare step draws it as passes into textures of its own (the key light's shadow map, then the
//! backdrop, the model and the floor into a multisampled linear picture), and its paint step only copies the
//! finished picture into egui's frame. Effects follow the model in a pass that tests against its depth and reads it
//! for soft particles, and haze last, over a copy of everything drawn before it.

use super::gpu::{self, Batch, EffectScene, Scene, MOVING};
use crate::parsers::model::pose::Mat4;
use std::collections::HashMap;
use super::lighting::{Cube, Lighting};
#[cfg(test)]
use super::Material;
use super::MeshTexture;
use crate::settings::CacheLimit;
use crate::ui::kept::OnCard;

/// Whether two optional lightings are the same one.
fn same_cubes(a: &Lighting, b: &Lighting) -> bool {
    let shared = |a: &Option<Cube>, b: &Option<Cube>| a.as_ref().zip(b.as_ref()).is_some_and(|(a,b)| Arc::ptr_eq(&a.levels,&b.levels));
    shared(&a.diffuse,&b.diffuse) && shared(&a.specular,&b.specular)
}

fn same(a: &Option<Arc<Lighting>>, b: &Option<Arc<Lighting>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same_cubes(a, b),
        (None, None) => true,
        _ => false,
    }
}
use crate::render::{self, targets::SceneTargets, wgpu, PipelineParts, DEPTH_FORMAT, SCENE_FORMAT};
use crate::ui::effects::look::{Bend, Blend, MAX_LAYERS, MAX_TEXTURES};
use crate::ui::effects::sim::{INSTANCE, PARTICLE, PHYSICS, VERTEX};
use crate::ui::effects::ParticleMesh;
use crate::ui::material_viewer::{Shading, SurfaceMap};
use eframe::egui::{self, Rect};
use eframe::egui_wgpu;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

mod graph_draw;

const SHADOW_SIZE: u32 = 2048;
const KEEP_MESHES: usize = 512;
/// How many materials compiled from the game's graphs are kept ready.
const KEEP_MATERIALS: usize = 128;
/// Bytes between one draw's settings and the next, which every device accepts as a dynamic offset.
const DRAW_STRIDE: u64 = 256;
/// The same for one effect draw's settings, which take more than 1024 bytes.
const EFFECT_STRIDE: u64 = 2048;
/// Floats per corner of a particle model: position, texture coordinates, normal.
const CORNER: usize = 8;
/// Bytes per vertex of a skinned mesh's bones and weights: four `u16` bone numbers, then four weights out of 255.
const SKIN_STRIDE: u64 = 12;
const SAMPLES: u32 = 4;
/// Bytes per copy of a model: the four rows of its matrix.
const COPY_STRIDE: u64 = 64;

/// What the window's side knows of the card's: why it cannot draw, and the pose it holds for each mesh it has.
#[derive(Default)]
struct Shared {
    failed: Option<String>,
    /// The device skins meshes itself, so a skinned mesh is sent in its bind pose with its bone matrices.
    skins: bool,
    /// The device flies, sorts and makes particle cards itself, so each particle is sent as its birth.
    flies: bool,
    meshes: HashMap<u64, (Option<u64>, bool)>,
    /// The device can time its passes.
    can_measure: bool,
    /// Something on screen shows the timings, so the passes are timed.
    measure: bool,
    timings: Timings,
}

/// How long each stretch of a picture's work takes, in milliseconds, averaged over the last frames.
#[derive(Default, Clone)]
pub struct Timings {
    pub card: Vec<(&'static str, f64)>,
    pub processor: Vec<(&'static str, f64)>,
}

/// Each frame weighs this much in the averages.
const LATEST: f64 = 0.1;

fn average(list: &mut Vec<(&'static str, f64)>, name: &'static str, ms: f64) {
    match list.iter_mut().find(|(n, _)| *n == name) {
        Some((_, mean)) => *mean += (ms - *mean) * LATEST,
        None => list.push((name, ms)),
    }
}

/// Adds a stretch of the processor's work to the timings, when they are shown.
pub(super) fn note(ctx: &egui::Context, name: &'static str, ms: f64) {
    if let Some(status) = status(ctx) {
        let mut shared = lock(&status);
        if shared.measure {
            average(&mut shared.timings.processor, name, ms);
        }
    }
}

/// Turns the timings on or off, and what they are so far; `None` when the device cannot time its passes.
pub(super) fn timings(ctx: &egui::Context, on: bool) -> Option<Timings> {
    let status = status(ctx)?;
    let mut shared = lock(&status);
    if !shared.can_measure {
        return None;
    }
    if shared.measure != on {
        shared.measure = on;
        shared.timings = Timings::default();
    }
    Some(shared.timings.clone())
}

/// Whether the device can time its passes.
pub(super) fn can_measure(ctx: &egui::Context) -> bool {
    status(ctx).is_some_and(|s| lock(&s).can_measure)
}

type Status = Arc<Mutex<Shared>>;

fn lock(status: &Status) -> MutexGuard<'_, Shared> {
    status.lock().unwrap_or_else(|e| e.into_inner())
}

fn status(ctx: &egui::Context) -> Option<Status> {
    ctx.data(|d| d.get_temp::<Status>(egui::Id::unique("mesh_preview_wgpu")))
}

/// Whether the window is drawn with wgpu and the preview draws there.
pub(super) fn installed(ctx: &egui::Context) -> bool {
    status(ctx).is_some()
}

/// Sets the preview up on the window's wgpu device. Called once, when the window is made.
pub fn install(state: &egui_wgpu::RenderState, ctx: &egui::Context) {
    let status = Status::default();
    let preview = Preview::new(state, status.clone());
    match &preview.pipelines {
        Ok(pipelines) => {
            let mut shared = lock(&status);
            shared.skins = pipelines.skinned.is_some();
            shared.flies = pipelines.flight.is_some();
        }
        Err(problem) => lock(&status).failed = Some(problem.clone()),
    }
    // wgpu ends the program on an error nobody catches; one here is reported and the preview falls back to software instead.
    let caught = status.clone();
    state.device.on_uncaptured_error(Arc::new(move |error| {
        eprintln!("wgpu: {}", error);
        lock(&caught).failed.get_or_insert_with(|| format!("the graphics card reported an error: {}", error));
    }));
    state.renderer.write().callback_resources.insert(preview);
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("mesh_preview_wgpu"), status));
}

/// Whether the card moves skinned meshes by their bones itself.
pub(super) fn skins(ctx: &egui::Context) -> bool {
    status(ctx).is_some_and(|s| lock(&s).skins)
}

/// Whether the card flies, sorts and makes particle cards itself.
pub(super) fn flies(ctx: &egui::Context) -> bool {
    status(ctx).is_some_and(|s| lock(&s).flies)
}

/// Why the graphics card cannot draw the preview, once that is known.
pub(super) fn problem(ctx: &egui::Context) -> Option<String> {
    status(ctx).and_then(|s| lock(&s).failed.clone())
}

/// Queues the picture for egui's painter; false when the graphics card cannot draw it and the caller should.
pub(super) fn draw(painter: &egui::Painter, view: gpu::View, look: gpu::Surround) -> bool {
    let Some(status) = status(painter.ctx()) else {
        return false;
    };
    let known = {
        let shared = lock(&status);
        if shared.failed.is_some() {
            return false;
        }
        shared.meshes.clone()
    };
    let rect = view.rect;
    let started = std::time::Instant::now();
    let wireframe = view.wireframe;
    let mut scene = gpu::scene(view, |serial| {
        let &(pose, has_edges) = known.get(&serial)?;
        (!wireframe || has_edges).then_some(pose)
    });
    scene.diagnostic = super::lab::diagnostic(painter.ctx());
    note(painter.ctx(), "scene", started.elapsed().as_secs_f64() * 1000.0);

    scene.surround(look, rect.size());
    let picture = Picture { scene, rect, pass: painter.ctx().cumulative_pass_nr(), slot: AtomicUsize::new(usize::MAX) };
    painter.add(egui_wgpu::Callback::new_paint_callback(rect, picture));
    true
}

/// One picture on its way through egui: drawn in `prepare`, copied in `paint`.
struct Picture {
    scene: Scene,
    rect: Rect,
    /// egui's pass the picture was asked for in, which tells the pictures of one frame from the next.
    pass: u64,
    /// Which of the preview's slots `prepare` drew it into.
    slot: AtomicUsize,
}

impl egui_wgpu::CallbackTrait for Picture {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(preview) = resources.get_mut::<Preview>() else {
            return Vec::new();
        };
        let pixels = |points: f32| (points * screen.pixels_per_point).round().clamp(1.0, 8192.0) as u32;
        let size = [pixels(self.rect.width()), pixels(self.rect.height())];
        let slot = preview.slot_for(self.pass);
        self.slot.store(slot, Ordering::Relaxed);
        let started = std::time::Instant::now();
        if let Err(problem) = preview.render(device, queue, encoder, slot, size, &self.scene) {
            lock(&preview.status).failed.get_or_insert(problem);
        }
        let mut shared = lock(&preview.status);
        if shared.measure {
            average(&mut shared.timings.processor, "encode and upload", started.elapsed().as_secs_f64() * 1000.0);
            if let Some(profiler) = &preview.profiler {
                let latest = profiler.latest.clone();
                for (name, ms) in latest {
                    average(&mut shared.timings.card, name, ms);
                }
            }
        }
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(preview) = resources.get::<Preview>() else {
            return;
        };
        let (Ok(pipelines), Some(Some(group))) = (&preview.pipelines, preview.slots.get(self.slot.load(Ordering::Relaxed)).map(|s| s.present.as_ref())) else {
            return;
        };
        pass.set_pipeline(&pipelines.present);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Every pass's settings for one picture, as `frame.wgsl` reads them.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FrameUniform {
    clip: [f32; 16],
    light_clip: [f32; 16],
    eye: [f32; 4],
    key: [f32; 4],
    fill: [f32; 4],
    up: [f32; 4],
    flat_light: [f32; 4],
    ray: [f32; 4],
    across: [f32; 4],
    rise: [f32; 4],
    line: [f32; 4],
    backdrop_top: [f32; 4],
    backdrop_bottom: [f32; 4],
    wire: [f32; 4],
    unclip: [f32; 16],
    key_light: [f32; 4],
    fill_light: [f32; 4],
    environment: [f32; 4],
    water: [f32;4],
    wind: [f32;4],
    clouds: [f32;4],
    drift: [f32;4],
    cube_turn: [f32; 4],
    occlusion: [f32; 4],
    probe: [f32; 4],
    sky: [f32; 4],
    player: [f32; 4],
    player_light: [f32; 4],
    centre: [f32; 4],
    lamps: [[f32; 8]; 32],
}

/// The preview's own lights, for a picture with no area around it: a warm key that casts the shadow and a cool fill.
pub(super) const KEY_LIGHT: [f32; 3] = [1.7, 1.65, 1.56];
pub(super) const FILL_LIGHT: [f32; 3] = [0.37, 0.4, 0.45];

/// What `present.wgsl` reads: what the picture is multiplied by before its tone curve.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PresentUniform {
    depth: [f32;4],
    fog: [f32;4],
    weather: [f32;4],
    focus: [f32;4],
    blur: [f32;4],
    exposure: [f32; 4],
    bloom: [f32; 4],
}

/// What `bloom.wgsl` reads: the cutoff, the intensity, the gather's weight and how many levels it gathers.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BloomUniform {
    cut: [f32; 4],
}

/// One pass of the bloom's chain: which of `bloom.wgsl`'s steps, what it reads, and the level it draws.
struct BloomStep {
    pipeline: usize,
    group: wgpu::BindGroup,
    into: wgpu::TextureView,
}

fn elapsed() -> f32 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f32()
}

fn upload_table(device: &wgpu::Device, queue: &wgpu::Queue, table: Option<&crate::parsers::env::ColourTable>) -> wgpu::TextureView {
    let n = table.map_or(1, |t| t.side as u32);
    let size = wgpu::Extent3d { width: n, height: n, depth_or_array_layers: n };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ENV colour table"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    if let Some(t) = table {
        queue.write_texture(
            texture.as_image_copy(),
            &t.texels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(n * 4), rows_per_image: Some(n) },
            size,
        );
    }
    texture.create_view(&Default::default())
}

impl PresentUniform {
    /// `mips`: how many the bloom's chain has.
    fn new(scene: &Scene, mips: usize) -> Self {
        // As ApplyToneMapping in postprocessuber.hlsl does for PoE 2: an exposure below 1 leaves the picture as it is.
        let env = scene.lighting.as_ref().map(|l| &l.env);
        let exposure = env.map_or(1.0, |e| e.exposure.max(1.0));
        let bloom = env.map_or([0.0; 4], |e| [0.0, 0.0, e.original_intensity, f32::from(mips > 0 && scene.bloom)]);
        let [near, far] = scene.depth_range;
        let mut settings =
            Self { exposure: [exposure, 0., 0., 0.], bloom, depth: [near, far, elapsed(), 0.], ..bytemuck::Zeroable::zeroed() };
        if let Some(e) = env {
            if e.table.is_some() {
                settings.exposure[1] = e.grade;
            }
            let fog = &e.world.fog;
            if e.fog_enabled {
                settings.fog = fog.colour;
                settings.depth[3] = fog.thickness.max(0.) * 0.00001;
                settings.exposure[2] = fog.disperse[0].max(1.);
                settings.exposure[3] = fog.turbulence * 0.01;
            }
            settings.weather = [e.rain[0], e.rain[1], e.rain[2].cos(), e.world.wind[0] * e.world.wind[3] * 0.001];
            if e.dof.enabled {
                let d = &e.dof;
                settings.focus = [d.focus, d.range, d.transition[0], d.transition[1]];
                settings.blur = [d.blur[0], d.blur[1], 0., 0.];
            }
        }
        settings
    }
}

/// One draw's settings, as `material.wgsl` reads them.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DrawUniform {
    tint: [f32; 4],
    glow_colour: [f32; 4],
    flags: [u32; 4],
    surface: [f32; 4],
    metal: [f32; 4],
}

/// `Draw::surface` and `Draw::metal` in `material.wgsl`, from how the material's base graph reads its maps.
fn shading_uniform(shading: &Shading) -> ([f32; 4], [f32; 4]) {
    let surface = [shading.specular, shading.normal_scale, if shading.flip_green { -1.0 } else { 1.0 }, shading.roughness as u8 as f32];
    (surface, [shading.metal_in_alpha as u8 as f32, shading.ground_repeat, f32::from(shading.water), f32::from(shading.wind)])
}

fn with(v: [f32; 3], w: f32) -> [f32; 4] {
    [v[0], v[1], v[2], w]
}

impl FrameUniform {
    fn new(scene: &Scene) -> Self {
        let ground = &scene.ground;
        let (top, bottom) = if scene.dark { ([0.125, 0.13, 0.165], [0.06, 0.06, 0.075]) } else { ([0.975, 0.975, 0.99], [0.87, 0.87, 0.9]) };
        let clip = render::depth_zero_to_one(scene.clip);
        let lighting = scene.lighting.as_ref();
        let cubes = lighting.and_then(|l| Some((l.diffuse.as_ref()?, l.specular.as_ref()?)));
        let clouds = lighting.map(|l| &l.env.world.clouds);
        let pitch = lighting.map_or(0., |l| l.env.world.cube_angles[1]);
        let (sin, cos) = lighting.map_or(0.0, |l| l.env.cube_turn).sin_cos();
        Self {
            key_light: with(lighting.map_or(KEY_LIGHT, |l| l.env.light), 0.0),
            fill_light: with(if lighting.is_some() { [0.0; 3] } else { FILL_LIGHT }, 0.0),
            environment: match (lighting, cubes) {
                (Some(l), Some((_, specular))) => [l.env.env_brightness, l.env.direct_light_env_ratio, (specular.levels.len() as f32 - 1.0).max(0.0), 1.0],
                _ => [1.0, 0.0, 0.0, 0.0],
            },
            cube_turn: [cos, sin, pitch.cos(), pitch.sin()],
            water: lighting.map_or([0.;4], |l| l.env.world.open_water),
            wind: lighting.map_or([0.;4], |l| {
                let [x,y,_,speed] = l.env.world.wind;
                [x*speed*0.001,y*speed*0.001,l.env.world.reflectiveness,1.]
            }),
            clouds: clouds.map_or([0.;4], |c| [c.intensity,c.midpoint,c.sharpness,c.frequency]),
            drift: clouds.map_or([0.;4], |c| [c.velocity[0],c.velocity[1],elapsed(),f32::from(lighting.is_some_and(|l| l.noise.is_some()))]),
            occlusion: [lighting.map_or(3.0, |l| l.env.occlusion_power), f32::from(lighting.is_none_or(|l| l.env.shadows)), 0.0, 0.0],
            probe: scene.probe,
            sky: [(scene.sky && cubes.is_some()) as u8 as f32, 0.0, 0.0, 0.0],
            player: scene.player,
            player_light: with(scene.player_light, 0.0),
            centre: with(scene.centre, lighting.map_or(0., |l| l.lamps.len().min(32) as f32)),
            lamps: std::array::from_fn(|i| {
                let Some((lamp, gain)) = lighting.and_then(|l| Some((l.lamps.get(i)?, l.env.local_gain))) else { return [0.; 8] };
                let [x,y,z] = lamp.at;
                let [r,g,b] = lamp.colour;
                [x,y,z,lamp.radius,r,g,b,gain]
            }),
            clip,
            unclip: render::invert(clip).unwrap_or([0.0; 16]),
            light_clip: render::depth_zero_to_one(scene.light_clip),
            eye: with(scene.eye, scene.reach),
            key: with(scene.key, scene.lit as u8 as f32),
            fill: with(scene.fill, 0.0),
            up: with(scene.up, 0.0),
            flat_light: with(scene.flat_light, scene.diagnostic as f32),
            ray: with(ground.ray, ground.level),
            across: with(ground.across, ground.step),
            rise: with(ground.rise, ground.axis as f32),
            line: with(ground.line, (scene.lit && ground.shaded) as u8 as f32),
            backdrop_top: with(top, 1.0),
            backdrop_bottom: with(bottom, 1.0),
            wire: if scene.dark { [1.0, 1.0, 1.0, 0.27] } else { [0.0, 0.0, 0.0, 0.27] },
        }
    }
}

/// One effect draw's settings, as `effect.wgsl` reads them.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct EffectUniform {
    kind: [[f32; 4]; MAX_LAYERS],
    how: [[f32; 4]; MAX_LAYERS],
    uv: [[f32; 4]; MAX_LAYERS],
    offset_cells: [[f32; 4]; MAX_LAYERS],
    turn: [[f32; 4]; MAX_LAYERS],
    remap: [[f32; 4]; MAX_LAYERS * 2],
    ramp: [[f32; 4]; 16],
    modes: [f32; 4],
    amounts: [f32; 4],
    bend: [f32; 4],
    soft: [f32; 4],
    alpha_step: [f32; 4],
    screen: [f32; 4],
    light: [f32; 4],
    vary: [f32; 4],
    muddle: [[f32; 4]; MAX_LAYERS],
    uv_ctrl: [f32; 4],
    ring: [[f32; 4]; 7],
    form: [[f32; 4]; MAX_LAYERS],
    sphere_at: [[f32; 4]; MAX_LAYERS],
    sphere_size: [[f32; 4]; MAX_LAYERS],
}

// Every effect draw's settings sit `EFFECT_STRIDE` apart, so they may not outgrow it.
const _: () = assert!(std::mem::size_of::<EffectUniform>() as u64 <= EFFECT_STRIDE);

/// Which way an effect draw blends: alpha, additive or premultiplied, as `amounts.w` in `effect.wgsl` numbers them.
fn blend_mode(draw: &gpu::EffectDraw) -> usize {
    match (draw.look.bend, draw.blend) {
        (Some(_), _) | (_, Blend::Alpha) => 0,
        (_, Blend::Additive) => 1,
        (_, Blend::Premultiplied) => 2,
    }
}

impl EffectUniform {
    /// `loaded` says which layers have their texture on the card; the textures in use are numbered in layer order.
    fn new(draw: &gpu::EffectDraw, loaded: &[bool; MAX_LAYERS], effects: &EffectScene, scene: &Scene, size: [u32; 2]) -> Self {
        let mut u: Self = bytemuck::Zeroable::zeroed();
        let look = &draw.look;
        let mut unit = 0;
        for (i, layer) in look.layers.iter().enumerate().take(MAX_LAYERS) {
            let has = loaded[i] && unit < MAX_TEXTURES;
            // A texture still on its way, or one that could not be read, is drawn as a soft dot.
            let shape = if layer.texture.is_some() && !has { 4.0 } else { layer.shape as f32 };
            u.kind[i] = [has as u8 as f32, shape, layer.channel as f32, layer.target as f32];
            u.how[i] = [layer.op as f32, layer.scalar, layer.srgb as u8 as f32, unit as f32];
            u.uv[i] = [layer.tiling[0], layer.tiling[1], layer.scroll[0], layer.scroll[1]];
            u.offset_cells[i] = [layer.offset[0], layer.offset[1], layer.frames[0], layer.frames[1]];
            u.turn[i] = [layer.jitter[0], layer.jitter[1], layer.rotation[0], layer.rotation[1]];
            u.remap[i * 2] = [layer.remap[0], layer.remap[1], layer.remap[2], layer.remap[3]];
            u.remap[i * 2 + 1] = [layer.remap[4], layer.remap[5], layer.remap[6], layer.remap[7]];
            u.muddle[i] = [layer.muddle[0], layer.muddle[1], layer.muddle[2], layer.pixel_uvs as u8 as f32];
            u.form[i] = [layer.radial as u8 as f32, layer.collapse, layer.unbound as u8 as f32, 0.0];
            u.sphere_at[i] = [layer.sphere[0], layer.sphere[1], layer.sphere[2], layer.sphere[3]];
            u.sphere_size[i] = [layer.sphere[4], layer.sphere[5], layer.sphere[6], layer.sphere[7]];
            if has {
                unit += 1;
            }
        }
        let ramp_mode = match (&look.ramp, look.ramp_from_alpha) {
            (None, _) => 0.0,
            (Some(_), true) => 1.0,
            (Some(_), false) if look.ramp_from_glow => 3.0,
            (Some(_), false) => 2.0,
        };
        if let Some(ramp) = &look.ramp {
            for (into, colour) in u.ramp.iter_mut().zip(ramp) {
                *into = with(*colour, 0.0);
            }
        }
        let (bend, amount) = match look.bend {
            None => (0.0, 0.0),
            Some(Bend::Shimmer(strength)) => (1.0, strength),
            Some(Bend::Blur(intensity)) => (2.0, intensity),
        };
        u.modes = [look.layers.len().min(MAX_LAYERS) as f32, ramp_mode, look.soft_edge as u8 as f32, look.luminance_alpha as u8 as f32];
        u.amounts = [look.erosion.clamp(0.0, 1.0), look.alpha_scale, effects.time, blend_mode(draw) as f32];
        u.bend = [bend, amount, draw.cells[0], draw.cells[1]];
        u.soft = with(look.soft_particle.unwrap_or([0.0; 3]), 0.0);
        u.alpha_step = look.alpha_step.map_or([0.0; 4], |[centre, steepness]| [1.0, centre, steepness, 0.0]);
        u.screen = [size[0] as f32, size[1] as f32, scene.depth_range[0], scene.depth_range[1]];
        u.light = [look.lit as u8 as f32, look.darken[0], look.darken[1], look.vary.is_some() as u8 as f32];
        u.vary = look.vary.unwrap_or([1.0, 1.0, 0.0, 0.0]);
        u.uv_ctrl = look.uv_ctrl;
        if let Some(ring) = &look.ring {
            let edge = |e: &crate::ui::effects::look::RingEdge| [[e.radius, e.by_alpha as u8 as f32, e.power, 0.0], e.ctrls];
            let ([a, b], [c, d]) = (edge(&ring.inner), edge(&ring.outer));
            let life = ring.life.unwrap_or([0.0; 8]);
            u.ring = [[1.0, ring.life.is_some() as u8 as f32, 0.0, 0.0], a, b, c, d, [life[0], life[1], life[2], life[3]], [life[4], life[5], life[6], life[7]]];
        }
        u
    }
}

struct GpuMesh {
    serial: u64,
    /// Position, normal and tangent, `MOVING` floats a vertex, rewritten when the pose changes.
    moving: wgpu::Buffer,
    uvs: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// Each triangle's three edges, six indices where the triangle has three, for the wireframe.
    lines: Option<wgpu::Buffer>,
    /// Each vertex's bones and weights (`SKIN_STRIDE` bytes), for a skinned mesh.
    skin: Option<wgpu::Buffer>,
    vertices: usize,
    index_count: usize,
    pose: Option<u64>,
    /// The last picture that drew it, by `Preview::drawn`.
    used: u64,
}

/// One draw of a model's triangles with one material: its settings' offset in the draws buffer.
struct Run<'a> {
    at: u32,
    range: std::ops::Range<u32>,
    group: &'a wgpu::BindGroup,
    hidden: bool,
}

/// One model of the picture ready to draw: its buffers, its runs, and its copies in the copies buffer.
struct Item<'a> {
    /// The picture's own model, which the card may skin.
    first: bool,
    mesh: &'a GpuMesh,
    runs: Vec<Run<'a>>,
    copies: std::ops::Range<u64>,
}

impl Item<'_> {
    fn count(&self) -> u32 {
        (self.copies.end - self.copies.start) as u32
    }
}

struct GpuMaterial {
    group: wgpu::BindGroup,
    /// Its textures and whether each was sent as sRGB, for the next material that shares one.
    textures: Vec<(std::sync::Weak<MeshTexture>, bool, wgpu::TextureView)>,
    flags: [u32; 4],
    glow_colour: [f32; 3],
    shading: Shading,
}

/// The bones and weights of each vertex as the skinned pipelines read them: four little-endian `u16`, then four bytes.
fn skin_bytes(skin: &[([u16; 4], [u8; 4])]) -> Vec<u8> {
    let mut out = Vec::with_capacity(skin.len() * SKIN_STRIDE as usize);
    for (bones, weights) in skin {
        for bone in bones {
            out.extend_from_slice(&bone.to_le_bytes());
        }
        out.extend_from_slice(weights);
    }
    out
}

/// Each triangle's edges as pairs of indices: a, b, b, c, c, a.
fn edges(indices: &[u32]) -> Vec<u32> {
    indices.chunks_exact(3).flat_map(|t| [t[0], t[1], t[1], t[2], t[2], t[0]]).collect()
}

/// A buffer that grows to what is written into it, for data sent anew each picture.
struct Stream {
    label: &'static str,
    usage: wgpu::BufferUsages,
    buffer: Option<wgpu::Buffer>,
}

impl Stream {
    fn new(label: &'static str, usage: wgpu::BufferUsages) -> Self {
        Self { label, usage, buffer: None }
    }

    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[u8]) -> Option<&wgpu::Buffer> {
        if data.is_empty() {
            return None;
        }
        let buffer = self.reserve(device, data.len() as u64);
        queue.write_buffer(buffer, 0, data);
        Some(buffer)
    }

    /// A buffer of at least `size` bytes, its contents whatever the card leaves there.
    fn reserve(&mut self, device: &wgpu::Device, size: u64) -> &wgpu::Buffer {
        if self.buffer.as_ref().is_none_or(|b| b.size() < size) {
            let size = size.next_power_of_two().max(256);
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor { label: Some(self.label), size, usage: self.usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }));
        }
        self.buffer.as_ref().expect("just made")
    }
}

/// The flight's settings, as `particle_sim.wgsl` reads them.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FlightSettings {
    eye: [f32; 4],
    count: [u32; 4],
}

/// The kept particles' settings, as `particle_pool.wgsl` reads them: the flight's, then the way the camera looks.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PoolSettings {
    eye: [f32; 4],
    count: [u32; 4],
    right: [f32; 4],
    up: [f32; 4],
    ahead: [f32; 4],
}

/// Bytes per particle's flight, and between one sort step's settings and the next.
const FLIGHT_STRIDE: u64 = 32;

/// The bitonic network's steps over `count` particles padded to a power of two: for each block size, each partner
/// distance down to one, each step's settings `SORT_STRIDE` bytes apart. Returns the padded length, the settings and the steps.
fn bitonic_steps(count: usize) -> (usize, Vec<u8>, usize) {
    let padded = count.next_power_of_two();
    let mut steps: Vec<[u32; 4]> = Vec::new();
    let mut k = 2;
    while k <= padded {
        let mut j = k / 2;
        while j > 0 {
            steps.push([j as u32, k as u32, count as u32, 0]);
            j /= 2;
        }
        k *= 2;
    }
    let mut bytes = vec![0u8; SORT_STRIDE as usize * steps.len().max(1)];
    for (i, step) in steps.iter().enumerate() {
        bytes[i * SORT_STRIDE as usize..i * SORT_STRIDE as usize + 16].copy_from_slice(bytemuck::bytes_of(step));
    }
    (padded, bytes, steps.len())
}
const SORT_STRIDE: u64 = 256;

fn storage_entry(binding: u32, visibility: wgpu::ShaderStages, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None }, count: None }
}

fn bound(buffer: &wgpu::Buffer, size: u64) -> wgpu::BindingResource<'_> {
    wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer, offset: 0, size: wgpu::BufferSize::new(size) })
}

/// What flies particles on the card: the flight, the sort into drawing order, and the cards made from them by blend.
struct FlightPipelines {
    simulate: wgpu::ComputePipeline,
    /// Flies the particles the card keeps on from the last frame and gives them their looks for their age.
    advance: wgpu::ComputePipeline,
    pool_layout: wgpu::BindGroupLayout,
    /// Lays the kept particles out in drawing order as instances of their models.
    lay: wgpu::ComputePipeline,
    lay_layout: wgpu::BindGroupLayout,
    begin: wgpu::ComputePipeline,
    sort: wgpu::ComputePipeline,
    flight_layout: wgpu::BindGroupLayout,
    order_layout: wgpu::BindGroupLayout,
    /// Group 2 of the flown cards: the effect's settings, then the particles, their flights and their order.
    cards_layout: wgpu::BindGroupLayout,
    cards: [wgpu::RenderPipeline; 3],
    /// The same cards drawn at half size, gathering colour and what still shows behind (`SceneTargets::low`).
    low_cards: [wgpu::RenderPipeline; 3],
    /// Lays the half-size effects over the picture.
    composite: wgpu::RenderPipeline,
    composite_layout: wgpu::BindGroupLayout,
}

impl FlightPipelines {
    fn new(device: &wgpu::Device, groups: [&wgpu::BindGroupLayout; 3], blends: &[wgpu::BlendState; 3], samples: u32) -> Result<Self, String> {
        let [frame_layout, material_layout, inputs_layout] = groups;
        let (compute, vertex, fragment) = (wgpu::ShaderStages::COMPUTE, wgpu::ShaderStages::VERTEX, wgpu::ShaderStages::FRAGMENT);
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries });
        let flight_layout = layout("preview particle flight", &[uniform_entry(0, compute, false), storage_entry(1, compute, true), storage_entry(2, compute, true), storage_entry(3, compute, false)]);
        let pool_layout = layout(
            "preview particle pool",
            &[
                uniform_entry(0, compute, false),
                storage_entry(1, compute, true),
                storage_entry(2, compute, true),
                storage_entry(3, compute, false),
                storage_entry(4, compute, true),
                storage_entry(5, compute, false),
                storage_entry(6, compute, false),
                storage_entry(7, compute, true),
                storage_entry(10, compute, false),
                storage_entry(11, compute, false),
            ],
        );
        let lay_layout = layout(
            "preview particle models",
            &[uniform_entry(0, compute, false), storage_entry(2, compute, true), storage_entry(4, compute, true), storage_entry(5, compute, false), storage_entry(6, compute, false), storage_entry(8, compute, true), storage_entry(9, compute, false), storage_entry(10, compute, false)],
        );
        let order_layout = layout("preview particle order", &[uniform_entry(0, compute, true), storage_entry(1, compute, true), storage_entry(2, compute, true), storage_entry(3, compute, false)]);
        let cards_layout = layout("preview flown cards", &[uniform_entry(0, fragment, true), storage_entry(1, vertex, true), storage_entry(2, vertex, true), storage_entry(3, vertex, true)]);
        let pipeline_layout = |label, groups: &[&wgpu::BindGroupLayout]| {
            let groups: Vec<Option<&wgpu::BindGroupLayout>> = groups.iter().copied().map(Some).collect();
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: &groups, immediate_size: 0 })
        };
        let compute_pipeline = |module: &wgpu::ShaderModule, layout: &wgpu::PipelineLayout, entry: &'static str| {
            render::checked(device, &format!("the particle {} pipeline", entry), || {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(entry), layout: Some(layout), module, entry_point: Some(entry), compilation_options: Default::default(), cache: None })
            })
        };
        let flight_module = render::module(device, "particle_sim", &[])?;
        let order_module = render::module(device, "particle_sort", &[])?;
        let flight_pipeline_layout = pipeline_layout("preview particle flight", &[&flight_layout]);
        let order_pipeline_layout = pipeline_layout("preview particle order", &[&order_layout]);
        let simulate = compute_pipeline(&flight_module, &flight_pipeline_layout, "simulate")?;
        let pool_module = render::module(device, "particle_pool", &[])?;
        let advance = compute_pipeline(&pool_module, &pipeline_layout("preview particle pool", &[&pool_layout]), "advance")?;
        let lay = compute_pipeline(&pool_module, &pipeline_layout("preview particle models", &[&lay_layout]), "lay")?;
        let begin = compute_pipeline(&order_module, &order_pipeline_layout, "begin")?;
        let sort = compute_pipeline(&order_module, &order_pipeline_layout, "sort")?;
        let cards_pipeline_layout = pipeline_layout("preview flown cards", &[frame_layout, material_layout, &cards_layout, inputs_layout]);
        let defines: &[&str] = if samples > 1 { &["FLOWN", "MULTISAMPLED"] } else { &["FLOWN"] };
        let module = render::module(device, "effect", defines)?;
        let made: Result<Vec<_>, String> = blends
            .iter()
            .map(|blend| {
                render::pipeline(
                    device,
                    PipelineParts {
                        label: "preview flown cards",
                        layout: &cards_pipeline_layout,
                        module: &module,
                        vertex_entry: "vs_main",
                        fragment_entry: "fs_main",
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        buffers: &[],
                        target: Some((SCENE_FORMAT, Some(*blend))),
                        depth: Some(render::depth(wgpu::CompareFunction::Less, false)),
                        cull: None,
                        samples,
                    },
                )
            })
            .collect();
        let cards = made?.try_into().map_err(|_| "three blends make three pipelines".to_string())?;
        // At half size the alpha keeps how much of what is behind still shows: a blend dims it by the card's alpha,
        // an added card leaves it.
        use wgpu::BlendFactor::{One, OneMinusSrcAlpha, Zero};
        let behind = |dims: bool| wgpu::BlendComponent { src_factor: Zero, dst_factor: if dims { OneMinusSrcAlpha } else { One }, operation: wgpu::BlendOperation::Add };
        let low_blends = [(blends[0].color, true), (blends[1].color, false), (blends[2].color, true)].map(|(color, dims)| wgpu::BlendState { color, alpha: behind(dims) });
        let mut low_defines = vec!["FLOWN", "LOW_RES"];
        if samples > 1 {
            low_defines.push("MULTISAMPLED");
        }
        let low_module = render::module(device, "effect", &low_defines)?;
        let made: Result<Vec<_>, String> = low_blends
            .iter()
            .map(|blend| {
                render::pipeline(
                    device,
                    PipelineParts {
                        label: "preview flown cards at half size",
                        layout: &cards_pipeline_layout,
                        module: &low_module,
                        vertex_entry: "vs_main",
                        fragment_entry: "fs_main",
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        buffers: &[],
                        target: Some((SCENE_FORMAT, Some(*blend))),
                        depth: None,
                        cull: None,
                        samples: 1,
                    },
                )
            })
            .collect();
        let low_cards = made?.try_into().map_err(|_| "three blends make three pipelines".to_string())?;
        let composite_layout = layout(
            "preview effects composite",
            &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: fragment, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: fragment, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: samples > 1 }, count: None },
                uniform_entry(2, fragment, false),
            ],
        );
        let composite_module = render::module(device, "effect_composite", if samples > 1 { &["MULTISAMPLED"] } else { &[] })?;
        let over = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: One, dst_factor: wgpu::BlendFactor::SrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: Zero, dst_factor: One, operation: wgpu::BlendOperation::Add },
        };
        let composite = render::pipeline(
            device,
            PipelineParts {
                label: "preview effects composite",
                layout: &pipeline_layout("preview effects composite", &[&composite_layout]),
                module: &composite_module,
                vertex_entry: "vs_screen",
                fragment_entry: "fs_main",
                topology: wgpu::PrimitiveTopology::TriangleList,
                buffers: &[],
                target: Some((SCENE_FORMAT, Some(over))),
                depth: Some(render::depth(wgpu::CompareFunction::Always, false)),
                cull: None,
                samples,
            },
        )?;
        Ok(Self { simulate, advance, pool_layout, lay, lay_layout, begin, sort, flight_layout, order_layout, cards_layout, cards, low_cards, composite, composite_layout })
    }
}

/// The particle models of one set of effects, with each model's run of corners.
struct Models {
    source: Arc<[ParticleMesh]>,
    corners: Option<wgpu::Buffer>,
    ranges: Vec<std::ops::Range<u32>>,
}

/// What one picture of a frame draws with apart from the others, since every picture is prepared before any is painted.
struct Slot {
    targets: Option<SceneTargets>,
    frame: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    light: wgpu::Buffer,
    light_group: wgpu::BindGroup,
    draws: wgpu::Buffer,
    draws_group: wgpu::BindGroup,
    capacity: usize,
    present: Option<wgpu::BindGroup>,
    table: Option<Arc<crate::parsers::env::ColourTable>>,
    present_settings: wgpu::Buffer,
    bloom_settings: wgpu::Buffer,
    /// Each step of the bloom's chain in order, rebuilt with the targets.
    bloom_groups: Option<Vec<BloomStep>>,
    /// The lighting whose cubes `frame_group` binds; none for the preview's own.
    frame_lighting: Option<Arc<Lighting>>,
    noise: Option<Arc<MeshTexture>>,
    /// The picture behind the effects and its depth, rebuilt with the targets.
    inputs: Option<wgpu::BindGroup>,
    cards: Stream,
    instances: Stream,
    effect_settings: Stream,
    models: Option<Models>,
    /// This picture's bone matrices, for a mesh the card skins.
    bones: Stream,
    /// The matrix of every copy of every model in the picture.
    placed: Stream,
    /// Every decal's box, by draw.
    decals: Stream,
    /// The particles the card flies, each emitter's motion, where each flight ends, the drawing order and the sort's steps.
    flown: Stream,
    physics: Stream,
    flights: Stream,
    order: Stream,
    sort_steps: Stream,
    flight_settings: wgpu::Buffer,
    /// The particles the card keeps: each slot's record and state, the life tables, each emitter's motion, and what
    /// `advance` leaves for the sort and the cards; then which pool and version the records are of.
    pool_records: Stream,
    pool_states: Stream,
    pool_tables: Stream,
    pool_physics: Stream,
    pool_particles: Stream,
    pool_flights: Stream,
    pool_order: Stream,
    pool_steps: Stream,
    pool_holds: Stream,
    pool_instances: Stream,
    /// The kept particles as the materials compiled from the game's graphs read them (`graph_draw::RENDER_BYTES` each),
    /// and each such draw's settings.
    pool_renders: Stream,
    /// The kept particles as the engine's `ParticleData`, for compiled graphs reading other particles.
    pool_engine: Stream,
    graph_settings: Stream,
    pool_settings: wgpu::Buffer,
    /// The full picture's size and the camera's near and far, for laying the half-size effects over it.
    composite_settings: wgpu::Buffer,
    pool_known: Option<(u64, u64)>,
}

struct Pipelines {
    frame_layout: wgpu::BindGroupLayout,
    material_layout: wgpu::BindGroupLayout,
    draw_layout: wgpu::BindGroupLayout,
    light_layout: wgpu::BindGroupLayout,
    present_layout: wgpu::BindGroupLayout,
    effect_layout: wgpu::BindGroupLayout,
    inputs_layout: wgpu::BindGroupLayout,
    /// The model drawn from vertices as they are, and skinned by its bones where the device can.
    still: ModelPipelines,
    skinned: Option<ModelPipelines>,
    bones_layout: wgpu::BindGroupLayout,
    /// Cards then models, each by `blend_mode`.
    effects: [[wgpu::RenderPipeline; 3]; 2],
    /// Decals, by alpha over what is below, or multiplying it.
    decals: [wgpu::RenderPipeline; 2],
    /// Ambient occlusion from the depth, multiplied into the picture.
    occlusion: wgpu::RenderPipeline,
    /// The reference balls, over the finished picture.
    probe: wgpu::RenderPipeline,
    /// The bloom's steps, by `BloomStep::pipeline`: the cutoff, a step down, the blur along x and along y, the gather.
    bloom: [wgpu::RenderPipeline; 5],
    bloom_layout: wgpu::BindGroupLayout,
    /// Particles flown on the card, where it has compute shaders and reads storage buffers while placing vertices.
    flight: Option<FlightPipelines>,
    ground: wgpu::RenderPipeline,
    backdrop: wgpu::RenderPipeline,
    present: wgpu::RenderPipeline,
    shadow_map: wgpu::TextureView,
    shadow_sampler: wgpu::Sampler,
    material_sampler: wgpu::Sampler,
    picture_sampler: wgpu::Sampler,
    /// Cubes are read linearly and clamped at their edges; an area with none binds `no_cube`, the preview's sky.
    cube_sampler: wgpu::Sampler,
    no_cube: wgpu::TextureView,
    white: wgpu::TextureView,
    /// The material of a draw that has none: every texture white.
    plain: wgpu::BindGroup,
}

/// What draws the model itself, the faces, their edges and their shadow, in one of the two vertex forms.
struct ModelPipelines {
    /// Without and with back faces culled.
    mesh: [wgpu::RenderPipeline; 2],
    wire: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
}

impl ModelPipelines {
    /// Every copy's matrix comes as the third vertex buffer, one a copy.
    /// `skinned`: the vertices come in their bind pose with their bones and weights, a fourth vertex buffer, and the pose's bone
    /// matrices are bound as group 3.
    fn new(device: &wgpu::Device, skinned: bool, model_layout: &wgpu::PipelineLayout, shadow_layout: &wgpu::PipelineLayout, samples: u32) -> Result<Self, String> {
        let defines: &[&str] = if skinned { &["SKINNED"] } else { &[] };
        let moving_attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4];
        let uv_attributes = wgpu::vertex_attr_array![3 => Float32x2];
        let skin_attributes = wgpu::vertex_attr_array![4 => Uint16x4, 5 => Unorm8x4];
        let copy_attributes = wgpu::vertex_attr_array![6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Float32x4];
        let mut buffers = vec![
            Some(wgpu::VertexBufferLayout { array_stride: (MOVING * 4) as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &moving_attributes }),
            Some(wgpu::VertexBufferLayout { array_stride: 8, step_mode: wgpu::VertexStepMode::Vertex, attributes: &uv_attributes }),
            Some(wgpu::VertexBufferLayout { array_stride: COPY_STRIDE, step_mode: wgpu::VertexStepMode::Instance, attributes: &copy_attributes }),
        ];
        if skinned {
            buffers.push(Some(wgpu::VertexBufferLayout { array_stride: SKIN_STRIDE, step_mode: wgpu::VertexStepMode::Vertex, attributes: &skin_attributes }));
        }
        let less = wgpu::CompareFunction::Less;
        let triangles = wgpu::PrimitiveTopology::TriangleList;
        let label = |still: &'static str, moving: &'static str| if skinned { moving } else { still };
        let mesh_module = render::module(device, "mesh", defines)?;
        let mesh = |cull| {
            render::pipeline(
                device,
                PipelineParts {
                    label: label("preview model", "preview skinned model"),
                    layout: model_layout,
                    module: &mesh_module,
                    vertex_entry: "vs_main",
                    fragment_entry: "fs_main",
                    topology: triangles,
                    buffers: &buffers,
                    target: Some((SCENE_FORMAT, None)),
                    depth: Some(render::depth(less, true)),
                    cull,
                    samples,
                },
            )
        };
        let over = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
        let wire = render::pipeline(
            device,
            PipelineParts {
                label: label("preview wireframe", "preview skinned wireframe"),
                layout: model_layout,
                module: &mesh_module,
                vertex_entry: "vs_wire",
                fragment_entry: "fs_wire",
                topology: wgpu::PrimitiveTopology::LineList,
                buffers: &buffers,
                target: Some((SCENE_FORMAT, Some(wgpu::BlendState { color: over, alpha: over }))),
                depth: Some(render::depth(wgpu::CompareFunction::LessEqual, false)),
                cull: None,
                samples,
            },
        )?;
        let shadow_module = render::module(device, "shadow", defines)?;
        let shadow = render::pipeline(
            device,
            PipelineParts {
                label: label("preview shadow", "preview skinned shadow"),
                layout: shadow_layout,
                module: &shadow_module,
                vertex_entry: "vs_main",
                fragment_entry: "fs_main",
                topology: triangles,
                buffers: &buffers,
                target: None,
                depth: Some(wgpu::DepthStencilState { bias: wgpu::DepthBiasState { constant: 4, slope_scale: 2.0, clamp: 0.0 }, ..render::depth(less, true) }),
                cull: None,
                samples: 1,
            },
        )?;
        Ok(Self { mesh: [mesh(None)?, mesh(Some(wgpu::Face::Back))?], wire, shadow })
    }
}

/// The card's side of the preview, kept in egui's callback resources.
struct Preview {
    status: Status,
    pipelines: Result<Pipelines, String>,
    samples: u32,
    meshes: HashMap<u64, GpuMesh>,
    /// Pictures drawn so far, to tell which meshes went longest unused.
    drawn: u64,
    materials: OnCard<GpuMaterial>,
    effect_textures: OnCard<wgpu::TextureView>,
    /// The materials compiled from the game's graphs, made ready to draw as the effects first need them.
    graphs: Option<graph_draw::Graphs>,
    /// The diffuse and specular cubes of the last areas drawn.
    cubes: Vec<(Arc<Lighting>, [wgpu::TextureView; 2])>,
    slots: Vec<Slot>,
    pass: u64,
    used: usize,
    /// Timestamps between the picture's passes, when something asked to measure them and the device can.
    profiler: Option<Profiler>,
}

/// At most this many timestamps are taken in one picture.
const MAX_MARKS: u32 = 32;

/// Timestamps the card writes between the passes of one picture, read back as how long each stretch took.
/// The window reads them a few pictures late, from a ring of buffers, so it never waits on the card; the benchmark
/// waits for each picture's.
pub(super) struct Profiler {
    set: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    ring: Vec<Readback>,
    /// The buffer this picture's marks go to, when one was free.
    at: Option<usize>,
    names: Vec<&'static str>,
    /// Nanoseconds a tick.
    period: f64,
    /// The last picture read back: each stretch's name and milliseconds.
    pub(super) latest: Vec<(&'static str, f64)>,
}

/// One picture's timestamps on their way back from the card.
struct Readback {
    buffer: wgpu::Buffer,
    names: Vec<&'static str>,
    /// The pass the copy into it was recorded in; it may be mapped only once that pass has gone to the card.
    pass: u64,
    state: Arc<std::sync::atomic::AtomicU8>,
}

const IDLE: u8 = 0;
const COPIED: u8 = 1;
const MAPPING: u8 = 2;
const MAPPED: u8 = 3;
/// Pictures whose timestamps may be on their way back at once.
const RING: usize = 4;

impl Profiler {
    /// The features a device needs to be measured; `None` when the adapter lacks them.
    #[cfg(test)]
    pub(super) fn features(adapter: &wgpu::Adapter) -> Option<wgpu::Features> {
        let wanted = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        adapter.features().contains(wanted).then_some(wanted)
    }

    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        let wanted = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        if !device.features().contains(wanted) {
            return None;
        }
        let set = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("preview timestamps"), ty: wgpu::QueryType::Timestamp, count: MAX_MARKS });
        let size = MAX_MARKS as u64 * 8;
        let resolved = device.create_buffer(&wgpu::BufferDescriptor { label: Some("preview timestamps"), size, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let ring = (0..RING)
            .map(|_| Readback {
                buffer: device.create_buffer(&wgpu::BufferDescriptor { label: Some("preview timestamps read"), size, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false }),
                names: Vec::new(),
                pass: 0,
                state: Arc::new(std::sync::atomic::AtomicU8::new(IDLE)),
            })
            .collect();
        Some(Self { set, resolved, ring, at: None, names: Vec::new(), period: queue.get_timestamp_period() as f64, latest: Vec::new() })
    }

    /// Before a picture in egui's pass `pass`: asks for what earlier passes measured, takes what has come back, and
    /// picks a free buffer for this picture's marks.
    fn begin(&mut self, pass: u64, measure: bool) {
        self.collect(|readback| readback.pass < pass);
        self.names.clear();
        self.at = self.ring.iter().position(|r| r.state.load(Ordering::Acquire) == IDLE).filter(|_| measure);
    }

    /// Maps the buffers `ready` allows, and reads those mapped.
    fn collect(&mut self, ready: impl Fn(&Readback) -> bool) {
        for readback in self.ring.iter_mut() {
            match readback.state.load(Ordering::Acquire) {
                COPIED if ready(readback) => {
                    readback.state.store(MAPPING, Ordering::Release);
                    let state = readback.state.clone();
                    readback.buffer.slice(..readback.names.len() as u64 * 8).map_async(wgpu::MapMode::Read, move |done| state.store(if done.is_ok() { MAPPED } else { IDLE }, Ordering::Release));
                }
                MAPPED => {
                    let ticks: Vec<u64> = match readback.buffer.slice(..readback.names.len() as u64 * 8).get_mapped_range() {
                        Ok(range) => bytemuck::cast_slice(&range).to_vec(),
                        Err(_) => Vec::new(),
                    };
                    readback.buffer.unmap();
                    readback.state.store(IDLE, Ordering::Release);
                    if ticks.len() >= 2 {
                        self.latest = ticks.windows(2).zip(&readback.names[1..]).map(|(t, name)| (*name, t[1].saturating_sub(t[0]) as f64 * self.period / 1e6)).collect();
                    }
                }
                _ => {}
            }
        }
    }

    /// The card's time when it gets here, named for the stretch that ends here.
    fn mark(&mut self, encoder: &mut wgpu::CommandEncoder, name: &'static str) {
        if self.at.is_some() && (self.names.len() as u32) < MAX_MARKS {
            encoder.write_timestamp(&self.set, self.names.len() as u32);
            self.names.push(name);
        }
    }

    /// Copies the picture's timestamps out, after its last pass.
    fn finish(&mut self, encoder: &mut wgpu::CommandEncoder, pass: u64) {
        let n = self.names.len() as u32;
        let Some(at) = self.at.take().filter(|_| n >= 2) else { return };
        encoder.resolve_query_set(&self.set, 0..n, &self.resolved, 0);
        let readback = &mut self.ring[at];
        encoder.copy_buffer_to_buffer(&self.resolved, 0, &readback.buffer, 0, n as u64 * 8);
        readback.names = std::mem::take(&mut self.names);
        readback.pass = pass;
        readback.state.store(COPIED, Ordering::Release);
    }

    /// Once the picture's work has gone to the card: waits for it, and gives each stretch's name and milliseconds.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn read(&mut self, device: &wgpu::Device) -> Vec<(&'static str, f64)> {
        self.latest.clear();
        self.collect(|_| true);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        self.collect(|_| true);
        self.latest.clone()
    }
}

/// Marks a stretch of the picture's work done, when it is being measured.
macro_rules! mark {
    ($profiler:expr, $encoder:expr, $name:literal) => {
        if let Some(profiler) = $profiler.as_mut() {
            profiler.mark($encoder, $name);
        }
    };
}

fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages, dynamic: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: dynamic, min_binding_size: None }, count: None }
}

fn texture_entry(binding: u32, sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
        count: None,
    }
}

fn sampler_entry(binding: u32, kind: wgpu::SamplerBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(kind), count: None }
}

fn uniform_buffer(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
}

fn data_buffer(device: &wgpu::Device, label: &str, data: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: data, usage })
}

/// The texture with every halving `MeshTexture` holds, as its mip levels.
fn upload(device: &wgpu::Device, queue: &wgpu::Queue, texture: &MeshTexture, srgb: bool) -> wgpu::TextureView {
    let base = &texture.levels[0];
    let size = wgpu::Extent3d { width: base.width as u32, height: base.height as u32, depth_or_array_layers: 1 };
    let made = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("preview material"),
        size,
        mip_level_count: texture.levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (mip, level) in texture.levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &made, mip_level: mip as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            level.pixels.as_flattened(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(level.width as u32 * 4), rows_per_image: Some(level.height as u32) },
            wgpu::Extent3d { width: level.width as u32, height: level.height as u32, depth_or_array_layers: 1 },
        );
    }
    made.create_view(&Default::default())
}

impl Pipelines {
    fn new(state: &egui_wgpu::RenderState, samples: u32) -> Result<Self, String> {
        let device = &state.device;
        let vertex = wgpu::ShaderStages::VERTEX;
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries });
        let cube_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: fragment,
            ty: wgpu::BindingType::Texture { sample_type: float, view_dimension: wgpu::TextureViewDimension::Cube, multisampled: false },
            count: None,
        };
        let frame_layout = layout(
            "preview frame",
            &[
                uniform_entry(0, vertex | fragment, false),
                texture_entry(1, wgpu::TextureSampleType::Depth),
                sampler_entry(2, wgpu::SamplerBindingType::Comparison),
                cube_entry(3),
                cube_entry(4),
                sampler_entry(5, wgpu::SamplerBindingType::Filtering),
                texture_entry(6,float),
            ],
        );
        let material_layout = layout(
            "preview material",
            &[sampler_entry(0, wgpu::SamplerBindingType::Filtering), texture_entry(1, float), texture_entry(2, float), texture_entry(3, float), texture_entry(4, float)],
        );
        let draw_layout = layout("preview draw", &[uniform_entry(0, fragment, true)]);
        let light_layout = layout("preview light", &[uniform_entry(0, vertex, false)]);
        let present_layout = layout(
            "preview present",
            &[texture_entry(0, float), sampler_entry(1, wgpu::SamplerBindingType::Filtering), uniform_entry(2, fragment, false), texture_entry(3, float), sampler_entry(4, wgpu::SamplerBindingType::Filtering),
            wgpu::BindGroupLayoutEntry { binding:5,visibility:fragment,ty:wgpu::BindingType::Texture { sample_type:float,view_dimension:wgpu::TextureViewDimension::D3,multisampled:false },count:None },
            wgpu::BindGroupLayoutEntry { binding:6,visibility:fragment,ty:wgpu::BindingType::Texture { sample_type:wgpu::TextureSampleType::Depth,view_dimension:wgpu::TextureViewDimension::D2,multisampled:samples>1 },count:None }],
        );
        // The vertex stage reads it too, for the ring a model particle may be scaled into.
        let effect_layout = layout("preview effect", &[uniform_entry(0, vertex | fragment, true)]);
        let depth_input = wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: fragment,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: samples > 1 },
            count: None,
        };
        let inputs_layout = layout("preview effect inputs", &[texture_entry(0, float), sampler_entry(1, wgpu::SamplerBindingType::Filtering), depth_input]);
        let pipeline_layout = |label, groups: &[&wgpu::BindGroupLayout]| {
            let groups: Vec<Option<&wgpu::BindGroupLayout>> = groups.iter().copied().map(Some).collect();
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: &groups, immediate_size: 0 })
        };
        let bones_layout = layout(
            "preview bones",
            &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: vertex, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None }],
        );
        let model_layout = pipeline_layout("preview model", &[&frame_layout, &material_layout, &draw_layout]);
        let shadow_layout = pipeline_layout("preview shadow", &[&light_layout, &material_layout, &draw_layout]);
        let skinned_layout = pipeline_layout("preview skinned model", &[&frame_layout, &material_layout, &draw_layout, &bones_layout]);
        let skinned_shadow_layout = pipeline_layout("preview skinned shadow", &[&light_layout, &material_layout, &draw_layout, &bones_layout]);
        let screen_layout = pipeline_layout("preview screen", &[&frame_layout]);
        let present_pipeline_layout = pipeline_layout("preview present", &[&present_layout]);
        let effect_pipeline_layout = pipeline_layout("preview effect", &[&frame_layout, &material_layout, &effect_layout, &inputs_layout]);

        let less = wgpu::CompareFunction::Less;
        let triangles = wgpu::PrimitiveTopology::TriangleList;
        let still = ModelPipelines::new(device, false, &model_layout, &shadow_layout, samples)?;
        // Skinning reads the bone matrices from a storage buffer in the vertex shader, which some older devices lack;
        // there the processor moves the vertices instead.
        let skins = state.adapter.get_downlevel_capabilities().flags.contains(wgpu::DownlevelFlags::VERTEX_STORAGE) && device.limits().max_storage_buffers_per_shader_stage > 0;
        let skinned = if skins { Some(ModelPipelines::new(device, true, &skinned_layout, &skinned_shadow_layout, samples)?) } else { None };
        let premultiplied = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
        let screen = |name: &str, blend, depth| -> Result<wgpu::RenderPipeline, String> {
            let module = render::module(device, name, &[])?;
            render::pipeline(
                device,
                PipelineParts {
                    label: name,
                    layout: &screen_layout,
                    module: &module,
                    vertex_entry: "vs_screen",
                    fragment_entry: "fs_main",
                    topology: triangles,
                    buffers: &[],
                    target: Some((SCENE_FORMAT, blend)),
                    depth: Some(depth),
                    cull: None,
                    samples,
                },
            )
        };
        let backdrop = screen("backdrop", None, render::depth(wgpu::CompareFunction::Always, false))?;
        let ground = screen("ground", Some(wgpu::BlendState { color: premultiplied, alpha: premultiplied }), render::depth(less, false))?;
        let mut defines = Vec::new();
        if state.target_format.is_srgb() { defines.push("TARGET_SRGB"); }
        if samples > 1 { defines.push("MULTISAMPLED"); }
        let present_module = render::module(device, "present", &defines)?;
        let present = render::pipeline(
            device,
            PipelineParts {
                label: "preview present",
                layout: &present_pipeline_layout,
                module: &present_module,
                vertex_entry: "vs_screen",
                fragment_entry: "fs_main",
                topology: triangles,
                buffers: &[],
                target: Some((state.target_format, None)),
                depth: None,
                cull: None,
                samples: 1,
            },
        )?;


        // Effects keep the picture's alpha as it is; only colour blends.
        let keep = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let colour = |src, dst| wgpu::BlendState { color: wgpu::BlendComponent { src_factor: src, dst_factor: dst, operation: wgpu::BlendOperation::Add }, alpha: keep };
        use wgpu::BlendFactor::{One, OneMinusSrcAlpha, SrcAlpha};
        let blends = [colour(SrcAlpha, OneMinusSrcAlpha), colour(One, One), colour(One, OneMinusSrcAlpha)];
        let card_attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4];
        let corner_attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 8 => Float32x3];
        let instance_attributes = wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x3, 4 => Float32x3, 5 => Float32x3, 6 => Float32x3, 7 => Float32x3, 9 => Float32];
        let card_buffers = [Some(wgpu::VertexBufferLayout { array_stride: (VERTEX * 4) as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &card_attributes })];
        let model_buffers = [
            Some(wgpu::VertexBufferLayout { array_stride: (CORNER * 4) as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &corner_attributes }),
            Some(wgpu::VertexBufferLayout { array_stride: (INSTANCE * 4) as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &instance_attributes }),
        ];
        let effects = |model: bool| -> Result<[wgpu::RenderPipeline; 3], String> {
            let mut defines = Vec::new();
            if model {
                defines.push("MODEL");
            }
            if samples > 1 {
                defines.push("MULTISAMPLED");
            }
            let module = render::module(device, "effect", &defines)?;
            let made: Result<Vec<_>, String> = blends
                .iter()
                .map(|blend| {
                    render::pipeline(
                        device,
                        PipelineParts {
                            label: if model { "preview effect models" } else { "preview effect cards" },
                            layout: &effect_pipeline_layout,
                            module: &module,
                            vertex_entry: "vs_main",
                            fragment_entry: "fs_main",
                            topology: triangles,
                            buffers: if model { &model_buffers } else { &card_buffers },
                            target: Some((SCENE_FORMAT, Some(*blend))),
                            depth: Some(render::depth(less, false)),
                            cull: None,
                            samples,
                        },
                    )
                })
                .collect();
            made?.try_into().map_err(|_| "three blends make three pipelines".to_string())
        };
        let effects = [effects(false)?, effects(true)?];
        let decal_pipeline_layout = pipeline_layout("preview decals", &[&frame_layout, &material_layout, &inputs_layout]);
        let decal_attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4];
        let decal_buffers = [Some(wgpu::VertexBufferLayout { array_stride: (gpu::DECAL * 4) as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &decal_attributes })];
        let multiply = wgpu::BlendState { color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Dst, dst_factor: wgpu::BlendFactor::Zero, operation: wgpu::BlendOperation::Add }, alpha: keep };
        let decal = |multiplies: bool| -> Result<wgpu::RenderPipeline, String> {
            let mut defines = Vec::new();
            if multiplies {
                defines.push("MULTIPLY");
            }
            if samples > 1 {
                defines.push("MULTISAMPLED");
            }
            let module = render::module(device, "decal", &defines)?;
            render::pipeline(
                device,
                PipelineParts {
                    label: if multiplies { "preview multiplying decals" } else { "preview decals" },
                    layout: &decal_pipeline_layout,
                    module: &module,
                    vertex_entry: "vs_main",
                    fragment_entry: "fs_main",
                    topology: triangles,
                    buffers: &decal_buffers,
                    target: Some((SCENE_FORMAT, Some(if multiplies { multiply } else { blends[0] }))),
                    // The box's far faces lie behind what it lays the decal on, so they are drawn whatever the depth.
                    depth: Some(render::depth(wgpu::CompareFunction::Always, false)),
                    cull: None,
                    samples,
                },
            )
        };
        let decals = [decal(false)?, decal(true)?];
        let probe_module = render::module(device, "probe", &[])?;
        let probe = render::pipeline(
            device,
            PipelineParts {
                label: "preview probe",
                layout: &screen_layout,
                module: &probe_module,
                vertex_entry: "vs_screen",
                fragment_entry: "fs_main",
                topology: triangles,
                buffers: &[],
                target: Some((SCENE_FORMAT, Some(wgpu::BlendState { color: premultiplied, alpha: premultiplied }))),
                depth: None,
                cull: None,
                samples,
            },
        )?;
        let occlusion_module = render::module(device, "occlusion", if samples > 1 { &["MULTISAMPLED"] } else { &[] })?;
        let occlusion = render::pipeline(
            device,
            PipelineParts {
                label: "preview occlusion",
                layout: &pipeline_layout("preview occlusion", &[&frame_layout, &inputs_layout]),
                module: &occlusion_module,
                vertex_entry: "vs_screen",
                fragment_entry: "fs_main",
                topology: triangles,
                buffers: &[],
                target: Some((SCENE_FORMAT, Some(multiply))),
                depth: None,
                cull: None,
                samples,
            },
        )?;
        let bloom_layout = layout("preview bloom", &[texture_entry(0, float), sampler_entry(1, wgpu::SamplerBindingType::Filtering), uniform_entry(2, fragment, false)]);
        let bloom_pipeline_layout = pipeline_layout("preview bloom", &[&bloom_layout]);
        let bloom_module = render::module(device, "bloom", &[])?;
        let bloom_step = |entry: &str| {
            render::pipeline(
                device,
                PipelineParts {
                    label: "preview bloom",
                    layout: &bloom_pipeline_layout,
                    module: &bloom_module,
                    vertex_entry: "vs_screen",
                    fragment_entry: entry,
                    topology: triangles,
                    buffers: &[],
                    target: Some((SCENE_FORMAT, None)),
                    depth: None,
                    cull: None,
                    samples: 1,
                },
            )
        };
        let bloom = [bloom_step("fs_cutoff")?, bloom_step("fs_down")?, bloom_step("fs_blur_x")?, bloom_step("fs_blur_y")?, bloom_step("fs_gather")?];
        let flies = skins && state.adapter.get_downlevel_capabilities().flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS) && device.limits().max_storage_buffers_per_shader_stage >= 3;
        let flight = if flies { Some(FlightPipelines::new(device, [&frame_layout, &material_layout, &inputs_layout], &blends, samples)?) } else { None };

        let shadow_map = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("preview shadow map"),
                size: wgpu::Extent3d { width: SHADOW_SIZE, height: SHADOW_SIZE, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let linear = wgpu::FilterMode::Linear;
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("preview shadow"), mag_filter: linear, min_filter: linear, compare: Some(wgpu::CompareFunction::LessEqual), ..Default::default() });
        let anisotropic = state.adapter.get_downlevel_capabilities().flags.contains(wgpu::DownlevelFlags::ANISOTROPIC_FILTERING);
        let repeat = wgpu::AddressMode::Repeat;
        let material_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("preview material"),
            address_mode_u: repeat,
            address_mode_v: repeat,
            mag_filter: linear,
            min_filter: linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: if anisotropic { 8 } else { 1 },
            ..Default::default()
        });
        let picture_sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("preview picture"), ..Default::default() });
        let cube_sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("preview cubes"), mag_filter: linear, min_filter: linear, mipmap_filter: wgpu::MipmapFilterMode::Linear, ..Default::default() });
        let no_cube = cube_view(device, &state.queue, &sky_cube());
        let white = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("preview white"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        state.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &white, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &[255; 4],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: Some(1) },
            wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        );
        let white = white.create_view(&Default::default());
        let plain = material_group(device, &material_layout, &material_sampler, [&white, &white, &white, &white]);
        Ok(Self {
            decals,
            occlusion,
            probe,
            bloom,
            bloom_layout,
            flight,
            still,
            skinned,
            bones_layout,
            effects,
            effect_layout,
            inputs_layout,
            frame_layout,
            material_layout,
            draw_layout,
            light_layout,
            present_layout,
            ground,
            backdrop,
            present,
            shadow_map,
            shadow_sampler,
            material_sampler,
            picture_sampler,
            cube_sampler,
            no_cube,
            white,
            plain,
        })
    }
}

fn material_group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, sampler: &wgpu::Sampler, views: [&wgpu::TextureView; 4]) -> wgpu::BindGroup {
    let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Sampler(sampler) }];
    entries.extend(views.iter().enumerate().map(|(i, view)| wgpu::BindGroupEntry { binding: i as u32 + 1, resource: wgpu::BindingResource::TextureView(view) }));
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("preview material"), layout, entries: &entries })
}

/// Every pass's group 0: the frame's settings, the shadow map, and the area's diffuse and specular cubes.
fn frame_group(device: &wgpu::Device, pipelines: &Pipelines, frame: &wgpu::Buffer, cubes: [&wgpu::TextureView; 2], noise: &wgpu::TextureView) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("preview frame"),
        layout: &pipelines.frame_layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&pipelines.shadow_map) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&pipelines.shadow_sampler) },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(cubes[0]) },
            wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(cubes[1]) },
            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&pipelines.cube_sampler) },
            wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(noise) },
        ],
    })
}

/// The preview's sky above and ground below as a cube, for a picture with no area around it: what `sky_light` in
/// `scene_light.wgsl` gives (the same colours), in the cube's own axes (its +y up). The preview's own shading reads
/// `sky_light` where there is no area; the engine's lighting, which compiled effect materials run, reads this cube.
fn sky_cube() -> Cube {
    const SKY: [f32; 3] = [0.44, 0.47, 0.52];
    const EARTH: [f32; 3] = [0.17, 0.16, 0.15];
    const SIDE: u32 = 8;
    let mut level = Vec::with_capacity((SIDE * SIDE * 6 * 4) as usize);
    for face in 0..6 {
        for row in 0..SIDE {
            for col in 0..SIDE {
                let u = 2.0 * (col as f32 + 0.5) / SIDE as f32 - 1.0;
                let v = 2.0 * (row as f32 + 0.5) / SIDE as f32 - 1.0;
                // The faces in their order (+x, -x, +y, -y, +z, -z), each texel's way out of the centre.
                let dir = match face {
                    0 => [1.0, -v, -u],
                    1 => [-1.0, -v, u],
                    2 => [u, 1.0, v],
                    3 => [u, -1.0, -v],
                    4 => [u, -v, 1.0],
                    _ => [-u, -v, -1.0],
                };
                let up = dir[1] / (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt() * 0.5 + 0.5;
                let colour = [0, 1, 2].map(|k| EARTH[k] + (SKY[k] - EARTH[k]) * up);
                level.extend(colour.iter().chain(&[1.0]).map(|&c| half::f16::from_f32(c).to_bits()));
            }
        }
    }
    Cube { size: SIDE, levels: vec![level].into() }
}

/// A cube's faces and mips on the card, as half floats.
fn cube_view(device: &wgpu::Device, queue: &wgpu::Queue, cube: &Cube) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("preview cube"),
        size: wgpu::Extent3d { width: cube.size, height: cube.size, depth_or_array_layers: 6 },
        mip_level_count: cube.levels.len().max(1) as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (mip, level) in cube.levels.iter().enumerate() {
        let side = (cube.size >> mip).max(1);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: mip as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            bytemuck::cast_slice(level),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(side * 8), rows_per_image: Some(side) },
            wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 6 },
        );
    }
    texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() })
}

fn draws_group(device: &wgpu::Device, pipelines: &Pipelines, buffer: &wgpu::Buffer) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("preview draws"),
        layout: &pipelines.draw_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<DrawUniform>() as u64) }),
        }],
    })
}

impl Slot {
    fn new(device: &wgpu::Device, pipelines: &Pipelines) -> Self {
        let frame = uniform_buffer(device, "preview frame", std::mem::size_of::<FrameUniform>() as u64);
        let frame_group = frame_group(device, pipelines, &frame, [&pipelines.no_cube, &pipelines.no_cube],&pipelines.white);
        let light = uniform_buffer(device, "preview light", 64);
        let light_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("preview light"),
            layout: &pipelines.light_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: light.as_entire_binding() }],
        });
        let capacity = 8;
        let draws = uniform_buffer(device, "preview draws", DRAW_STRIDE * capacity as u64);
        let draws_group = draws_group(device, pipelines, &draws);
        Self {
            targets: None,
            frame,
            frame_group,
            light,
            light_group,
            draws,
            draws_group,
            capacity,
            present: None,
            table: None,
            present_settings: uniform_buffer(device, "preview present", std::mem::size_of::<PresentUniform>() as u64),
            bloom_settings: uniform_buffer(device, "preview bloom", std::mem::size_of::<BloomUniform>() as u64),
            bloom_groups: None,
            frame_lighting: None,
            noise: None,
            inputs: None,
            cards: Stream::new("preview effect cards", wgpu::BufferUsages::VERTEX),
            instances: Stream::new("preview effect instances", wgpu::BufferUsages::VERTEX),
            effect_settings: Stream::new("preview effect settings", wgpu::BufferUsages::UNIFORM),
            models: None,
            bones: Stream::new("preview bones", wgpu::BufferUsages::STORAGE),
            placed: Stream::new("preview copies", wgpu::BufferUsages::VERTEX),
            decals: Stream::new("preview decals", wgpu::BufferUsages::VERTEX),
            flown: Stream::new("preview flown particles", wgpu::BufferUsages::STORAGE),
            physics: Stream::new("preview particle physics", wgpu::BufferUsages::STORAGE),
            flights: Stream::new("preview particle flights", wgpu::BufferUsages::STORAGE),
            order: Stream::new("preview particle order", wgpu::BufferUsages::STORAGE),
            sort_steps: Stream::new("preview particle sort", wgpu::BufferUsages::UNIFORM),
            flight_settings: uniform_buffer(device, "preview particle flight", std::mem::size_of::<FlightSettings>() as u64),
            pool_records: Stream::new("preview particle records", wgpu::BufferUsages::STORAGE),
            pool_states: Stream::new("preview particle states", wgpu::BufferUsages::STORAGE),
            pool_tables: Stream::new("preview particle tables", wgpu::BufferUsages::STORAGE),
            pool_physics: Stream::new("preview particle pool physics", wgpu::BufferUsages::STORAGE),
            pool_particles: Stream::new("preview kept particles", wgpu::BufferUsages::STORAGE),
            pool_flights: Stream::new("preview kept flights", wgpu::BufferUsages::STORAGE),
            pool_order: Stream::new("preview kept order", wgpu::BufferUsages::STORAGE),
            pool_steps: Stream::new("preview kept sort", wgpu::BufferUsages::UNIFORM),
            pool_holds: Stream::new("preview kept bones", wgpu::BufferUsages::STORAGE),
            pool_instances: Stream::new("preview kept models", wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX),
            pool_renders: Stream::new("preview kept particles to draw", wgpu::BufferUsages::STORAGE),
            pool_engine: Stream::new("preview kept particles as the engine's", wgpu::BufferUsages::STORAGE),
            graph_settings: Stream::new("preview compiled draws", wgpu::BufferUsages::UNIFORM),
            pool_settings: uniform_buffer(device, "preview particle pool", std::mem::size_of::<PoolSettings>() as u64),
            composite_settings: uniform_buffer(device, "preview effects composite", 16),
            pool_known: None,
        }
    }
}

impl Preview {
    fn new(state: &egui_wgpu::RenderState, status: Status) -> Self {
        let samples = render::samples(&state.adapter, &[SCENE_FORMAT, DEPTH_FORMAT], SAMPLES);
        let profiler = Profiler::new(&state.device, &state.queue);
        lock(&status).can_measure = profiler.is_some();
        Self { status, pipelines: Pipelines::new(state, samples), samples, meshes: HashMap::new(), drawn: 0, materials: OnCard::default(), effect_textures: OnCard::default(), graphs: None, cubes: Vec::new(), slots: Vec::new(), pass: u64::MAX, used: 0, profiler }
    }

    /// The slot for the next picture of egui's pass `pass`; slots no picture of the last pass used are let go.
    fn slot_for(&mut self, pass: u64) -> usize {
        if pass != self.pass {
            self.slots.truncate(self.used);
            self.pass = pass;
            self.used = 0;
        }
        self.used += 1;
        self.used - 1
    }

    /// The batch's mesh buffers, sent first if the card has not seen it, and moved to the batch's pose.
    fn mesh(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, batch: &Batch, wireframe: bool) {
        if !self.meshes.contains_key(&batch.mesh) {
            let Some(geometry) = batch.geometry.as_ref().filter(|g| g.vertices > 0 && !g.indices.is_empty() && g.uvs.len() == g.vertices * 2) else {
                return;
            };
            // A mesh larger than the device lets a buffer be is left out rather than failing the picture.
            let largest = ((geometry.vertices * MOVING * 4) as u64).max((geometry.indices.len() * 4) as u64);
            if largest > device.limits().max_buffer_size {
                return;
            }
            let vertex = wgpu::BufferUsages::VERTEX;
            self.meshes.insert(
                batch.mesh,
                GpuMesh {
                    serial: batch.mesh,
                    moving: device.create_buffer(&wgpu::BufferDescriptor { label: Some("preview pose"), size: (geometry.vertices * MOVING * 4) as u64, usage: vertex | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
                    uvs: data_buffer(device, "preview uvs", bytemuck::cast_slice(&geometry.uvs), vertex),
                    indices: data_buffer(device, "preview indices", bytemuck::cast_slice(&geometry.indices), wgpu::BufferUsages::INDEX),
                    lines: None,
                    skin: (geometry.skin.len() == geometry.vertices).then(|| data_buffer(device, "preview skin", &skin_bytes(&geometry.skin), vertex)),
                    vertices: geometry.vertices,
                    index_count: geometry.indices.len(),
                    pose: None,
                    used: 0,
                },
            );
        }
        let Some(mesh) = self.meshes.get_mut(&batch.mesh) else { return };
        // On large worlds the edge buffer alone can be hundreds of MB.
        if wireframe && mesh.lines.is_none() {
            if let Some(g) = &batch.geometry {
                if g.indices.len() as u64 * 8 <= device.limits().max_buffer_size {
                    mesh.lines = Some(data_buffer(device, "preview edges", bytemuck::cast_slice(&edges(&g.indices)), wgpu::BufferUsages::INDEX));
                }
            }
        }
        mesh.used = self.drawn;
        if let Some(moving) = batch.moving.as_ref().filter(|m| m.len() == mesh.vertices * MOVING && mesh.pose != Some(batch.pose)) {
            queue.write_buffer(&mesh.moving, 0, bytemuck::cast_slice(moving));
            mesh.pose = Some(batch.pose);
        }
    }

    /// Lets the meshes go that went longest undrawn, past `KEEP_MESHES`, keeping those this picture draws.
    fn forget_meshes(&mut self) {
        if self.meshes.len() <= KEEP_MESHES {
            return;
        }
        let mut ages: Vec<(u64, u64)> = self.meshes.values().filter(|m| m.used != self.drawn).map(|m| (m.used, m.serial)).collect();
        ages.sort_unstable();
        for (_, serial) in ages.into_iter().take(self.meshes.len() - KEEP_MESHES) {
            self.meshes.remove(&serial);
        }
    }

    /// The card's copy of each draw's material, sent the first time it is drawn.
    fn materials(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene) -> Vec<Vec<Option<usize>>> {
        let Ok(pipelines) = &self.pipelines else {
            return Vec::new();
        };
        let decals = scene.decals.iter().map(|d| &d.material);
        for material in scene.batches.iter().flat_map(|b| &b.draws).filter_map(|d| d.material.as_ref()).chain(decals) {
            if let Some(at) = self.materials.place(material) {
                self.materials.draw(at);
                continue;
            }
            let mut textures = Vec::new();
            let mut send = |texture: Option<&Arc<MeshTexture>>, srgb: bool| -> Option<wgpu::TextureView> {
                let texture = texture?;
                let sent = self.materials.values().flat_map(|m| &m.textures).find(|(known, as_srgb, _)| *as_srgb == srgb && std::ptr::eq(known.as_ptr(), Arc::as_ptr(texture)));
                let view = sent.map_or_else(|| upload(device, queue, texture, srgb), |(_, _, view)| view.clone());
                textures.push((Arc::downgrade(texture), srgb, view.clone()));
                Some(view)
            };
            let colour = send(material.colour.as_ref(), true);
            let surface = send(material.surface.as_ref().map(|(t, _)| t), false);
            let glow = send(material.glow.as_ref().map(|g| &g.texture), true);
            let mask = send(material.glow.as_ref().and_then(|g| g.mask.as_ref()), false);
            let kind = match material.surface.as_ref().map(|(_, packing)| *packing) {
                Some(SurfaceMap::NormalGlossAo) => 1,
                Some(SurfaceMap::NormalSpec) => 2,
                None => 0,
            };
            let cut_out = material.colour.as_ref().is_some_and(|t| t.cut_out);
            let glow_kind = if glow.is_none() { 0 } else if mask.is_some() { 2 } else { 1 };
            let views = [&colour, &surface, &glow, &mask].map(|v| v.as_ref().unwrap_or(&pipelines.white));
            let group = material_group(device, &pipelines.material_layout, &pipelines.material_sampler, views);
            // A texture sent both ways is on the card twice; its address, never odd, tells the two apart.
            let parts = textures.iter().filter_map(|(texture, srgb, _)| Some((texture.as_ptr() as usize | usize::from(*srgb), texture.upgrade()?.bytes()))).collect();
            let gpu = GpuMaterial { group, textures, flags: [colour.is_some() as u32, cut_out as u32, kind, glow_kind], glow_colour: material.glow.as_ref().map_or([0.0; 3], |g| g.colour), shading: material.shading };
            self.materials.put(material, parts, gpu);
        }
        let find = |d: &gpu::Draw| self.materials.place(d.material.as_ref()?);
        scene.batches.iter().map(|b| b.draws.iter().map(find).collect()).collect()
    }

    /// Each effect draw's textures by layer, sending any the card has not seen.
    fn effect_units(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene) -> Vec<[Option<wgpu::TextureView>; MAX_LAYERS]> {
        let Some(effects) = &scene.effects else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(effects.draws.len());
        for draw in &effects.draws {
            let mut units: [Option<wgpu::TextureView>; MAX_LAYERS] = Default::default();
            for (unit, material) in units.iter_mut().zip(&draw.textures) {
                let Some((material, colour)) = material.as_ref().and_then(|m| Some((m, m.colour.as_ref()?))) else { continue };
                if let Some(at) = self.effect_textures.place(material) {
                    *unit = Some(self.effect_textures.draw(at).clone());
                    continue;
                }
                let view = upload(device, queue, colour, false);
                self.effect_textures.put(material, vec![(Arc::as_ptr(colour) as usize, colour.bytes())], view.clone());
                *unit = Some(view);
            }
            out.push(units);
        }
        out
    }

    fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, slot: usize, size: [u32; 2], scene: &Scene) -> Result<(), String> {
        if lock(&self.status).failed.is_some() {
            return Ok(());
        }
        self.drawn += 1;
        for batch in &scene.batches {
            self.mesh(device, queue, batch, scene.wireframe);
        }
        self.forget_meshes();
        // One limit for all three, the few textures of effects before the many of models.
        let mut most = CacheLimit::GpuMaterials.bytes();
        self.effect_textures.next_picture(most);
        most = most.saturating_sub(self.effect_textures.bytes());
        if let Some(graphs) = &mut self.graphs {
            graphs.textures.next_picture(most);
            most = most.saturating_sub(graphs.textures.bytes());
        }
        self.materials.next_picture(most);
        let materials = self.materials(device, queue, scene);
        let effect_units = self.effect_units(device, queue, scene);
        lock(&self.status).meshes = self.meshes.values().map(|m| (m.serial, (m.pose, m.lines.is_some()))).collect();
        let Ok(pipelines) = &self.pipelines else {
            return Ok(());
        };
        while self.slots.len() <= slot {
            self.slots.push(Slot::new(device, pipelines));
        }
        let picture = &mut self.slots[slot];
        if picture.targets.as_ref().is_none_or(|t| t.size != size) {
            let targets = SceneTargets::new(device, size, self.samples);
            picture.present = None;
            // BuildBloomPass's order: the cutoff from the finished picture into level nought, each level down from the one
            // before, each level past nought blurred along x into the spare chain and along y back, then the gather from
            // every level into the spare's level nought.
            let (levels, spare) = (&targets.bloom_mips, &targets.bloom_spare);
            let mut order: Vec<(usize, &wgpu::TextureView, &wgpu::TextureView)> = vec![(0, &targets.colour, &levels[0])];
            order.extend((1..levels.len()).map(|level| (1, &levels[level - 1], &levels[level])));
            for level in 1..levels.len() {
                order.push((2, &levels[level], &spare[level]));
                order.push((3, &spare[level], &levels[level]));
            }
            order.push((4, &targets.bloom, &spare[0]));
            let groups = order
                .into_iter()
                .map(|(pipeline, source, into)| BloomStep {
                    pipeline,
                    group: device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("preview bloom"),
                        layout: &pipelines.bloom_layout,
                        entries: &[
                            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(source) },
                            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&pipelines.cube_sampler) },
                            wgpu::BindGroupEntry { binding: 2, resource: picture.bloom_settings.as_entire_binding() },
                        ],
                    }),
                    into: into.clone(),
                })
                .collect();
            picture.bloom_groups = Some(groups);
            picture.inputs = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("preview effect inputs"),
                layout: &pipelines.inputs_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&targets.behind) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&pipelines.picture_sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&targets.depth) },
                ],
            }));
            picture.targets = Some(targets);
        }
        let table = scene.lighting.as_ref().and_then(|l| l.env.table.clone());
        if picture.present.is_none() || table.as_ref().map(Arc::as_ptr) != picture.table.as_ref().map(Arc::as_ptr) {
            let targets = picture.targets.as_ref().unwrap();
            let lut = upload_table(device,queue,table.as_deref());
            picture.table = table;
            picture.present = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("preview present"),
                layout: &pipelines.present_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&targets.colour) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&pipelines.picture_sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: picture.present_settings.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&targets.bloom_spare[0]) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&pipelines.cube_sampler) },
                    wgpu::BindGroupEntry { binding:5, resource:wgpu::BindingResource::TextureView(&lut) },
                    wgpu::BindGroupEntry { binding:6, resource:wgpu::BindingResource::TextureView(&targets.depth) },
                ],
            }));
        }
        let total: usize = scene.batches.iter().map(|b| b.draws.len()).sum();
        if picture.capacity < total {
            picture.capacity = total.next_power_of_two();
            picture.draws = uniform_buffer(device, "preview draws", DRAW_STRIDE * picture.capacity as u64);
            picture.draws_group = draws_group(device, pipelines, &picture.draws);
        }

        // The area's cubes, sent the first time it is drawn, and bound in the frame's group when it changes.
        let lighting = scene.lighting.as_ref().filter(|l| l.diffuse.is_some() && l.specular.is_some());
        let noise = scene.lighting.as_ref().and_then(|l| l.noise.as_ref());
        if !same(&picture.frame_lighting, &lighting.cloned()) || noise.map(Arc::as_ptr) != picture.noise.as_ref().map(Arc::as_ptr) {
            let views = match lighting {
                Some(l) => {
                    if !self.cubes.iter().any(|(known, _)| same_cubes(known, l)) {
                        let (diffuse, specular) = (l.diffuse.as_ref().expect("filtered"), l.specular.as_ref().expect("filtered"));
                        self.cubes.push((l.clone(), [cube_view(device, queue, diffuse), cube_view(device, queue, specular)]));
                        if self.cubes.len() > 2 {
                            self.cubes.remove(0);
                        }
                    }
                    let (_, views) = self.cubes.iter().find(|(known, _)| same_cubes(known, l)).expect("just sent");
                    [&views[0], &views[1]]
                }
                None => [&pipelines.no_cube, &pipelines.no_cube],
            };
            let texture = noise.map(|n| upload(device,queue,n,false));
            picture.frame_group = frame_group(device, pipelines, &picture.frame, views, texture.as_ref().unwrap_or(&pipelines.white));
            picture.noise = noise.cloned();
            picture.frame_lighting = lighting.cloned();
        }
        queue.write_buffer(&picture.frame, 0, bytemuck::bytes_of(&FrameUniform::new(scene)));
        let mips = picture.targets.as_ref().map_or(0, |t| t.bloom_mips.len());
        queue.write_buffer(&picture.present_settings, 0, bytemuck::bytes_of(&PresentUniform::new(scene, mips)));
        if let Some(env) = scene.lighting.as_ref().map(|l| &l.env) {
            let levels = mips.saturating_sub(1) as f32;
            queue.write_buffer(&picture.bloom_settings, 0, bytemuck::bytes_of(&BloomUniform { cut: [env.bloom_cutoff, env.bloom_intensity(), env.bloom_radius.max(0.0), levels] }));
        }
        queue.write_buffer(&picture.light, 0, bytemuck::cast_slice(&render::depth_zero_to_one(scene.light_clip)));
        // Each batch's draws follow the one before's in the draws buffer, and its copies the one before's in the copies buffer.
        let mut settings = vec![0u8; DRAW_STRIDE as usize * total];
        let mut placed: Vec<Mat4> = Vec::new();
        let mut items: Vec<Item> = Vec::new();
        let mut first_draw = 0;
        for (b, (batch, materials)) in scene.batches.iter().zip(&materials).enumerate() {
            for (i, (draw, material)) in batch.draws.iter().zip(materials).enumerate() {
                let material = material.map(|at| &self.materials[at]);
                let (surface, metal) = shading_uniform(material.map_or(&Shading::default(), |m| &m.shading));
                let uniform = DrawUniform {
                    tint: with(draw.tint, draw.darkest),
                    glow_colour: with(material.map_or([0.0; 3], |m| m.glow_colour), 0.0),
                    flags: material.map_or([0; 4], |m| m.flags),
                    surface,
                    metal,
                };
                let at = (first_draw + i) * DRAW_STRIDE as usize;
                settings[at..at + std::mem::size_of::<DrawUniform>()].copy_from_slice(bytemuck::bytes_of(&uniform));
            }
            let base = placed.len() as u64;
            placed.extend_from_slice(&batch.placed);
            if let Some(mesh) = self.meshes.get(&batch.mesh).filter(|m| m.pose.is_some() && !batch.placed.is_empty()) {
                // Each draw that fits in the mesh's indices, with its material's textures.
                let runs = batch
                    .draws
                    .iter()
                    .zip(materials)
                    .enumerate()
                    .filter(|(_, (draw, _))| draw.count > 0 && draw.first + draw.count <= mesh.index_count)
                    .map(|(i, (draw, material))| Run {
                        at: ((first_draw + i) as u64 * DRAW_STRIDE) as u32,
                        range: draw.first as u32..(draw.first + draw.count) as u32,
                        group: material.map_or(&pipelines.plain, |at| &self.materials[at].group),
                        hidden: draw.hidden,
                    })
                    .collect();
                items.push(Item { first: b == 0, mesh, runs, copies: base..placed.len() as u64 });
            }
            first_draw += batch.draws.len();
        }
        if !settings.is_empty() {
            queue.write_buffer(&picture.draws, 0, &settings);
        }
        let Some(copies) = picture.placed.write(device, queue, bytemuck::cast_slice(&placed)).cloned() else {
            return Ok(());
        };

        // A skinned mesh the card can move: its bones and weights, and this pose's bone matrices as group 3.
        let first = items.first().filter(|item| item.first).map(|item| item.mesh);
        let skinning = match (first, scene.bones.as_ref(), pipelines.skinned.as_ref()) {
            (Some(mesh), Some(bones), Some(skinned)) if !bones.is_empty() => mesh.skin.as_ref().and_then(|skin| {
                let buffer = picture.bones.write(device, queue, bytemuck::cast_slice(bones))?.clone();
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("preview bones"),
                    layout: &pipelines.bones_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &buffer, offset: 0, size: wgpu::BufferSize::new((bones.len() * 64) as u64) }),
                    }],
                });
                Some((skin, group, skinned))
            }),
            _ => None,
        };
        let skinned = |item: &Item| item.first && skinning.is_some();
        let models = |item: &Item| skinning.as_ref().filter(|_| item.first).map_or(&pipelines.still, |(_, _, skinned)| *skinned);
        let bind = |pass: &mut wgpu::RenderPass, item: &Item| {
            pass.set_vertex_buffer(0, item.mesh.moving.slice(..));
            pass.set_vertex_buffer(1, item.mesh.uvs.slice(..));
            pass.set_vertex_buffer(2, copies.slice(item.copies.start * COPY_STRIDE..item.copies.end * COPY_STRIDE));
            pass.set_index_buffer(item.mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            if let (Some((skin, group, _)), true) = (&skinning, skinned(item)) {
                pass.set_vertex_buffer(3, skin.slice(..));
                pass.set_bind_group(3, group, &[]);
            }
        };

        let measure = lock(&self.status).measure;
        if let Some(profiler) = self.profiler.as_mut() {
            if measure {
                let _ = device.poll(wgpu::PollType::Poll);
            }
            profiler.begin(self.pass, measure);
        }
        mark!(self.profiler, encoder, "begin");
        // Cleared even with no model to cast a shadow, since lit effects read it too.
        if scene.lit && scene.lighting.as_ref().is_none_or(|l| l.env.shadows) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("preview shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &pipelines.shadow_map,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &picture.light_group, &[]);
            for item in &items {
                pass.set_pipeline(&models(item).shadow);
                bind(&mut pass, item);
                // A material the game draws only as a shadow still casts one.
                for run in &item.runs {
                    pass.set_bind_group(1, run.group, &[]);
                    pass.set_bind_group(2, &picture.draws_group, &[run.at]);
                    pass.draw_indexed(run.range.clone(), 0, 0..item.count());
                }
            }
        }

        mark!(self.profiler, encoder, "shadow");
        let targets = picture.targets.as_ref().expect("the targets were just made");
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("preview picture"),
                color_attachments: &[Some(targets.colour_attachment(Some(wgpu::Color::BLACK)))],
                depth_stencil_attachment: Some(targets.depth_attachment()),
                ..Default::default()
            });
            pass.set_bind_group(0, &picture.frame_group, &[]);
            pass.set_pipeline(&pipelines.backdrop);
            pass.draw(0..3, 0..1);
            for item in &items {
                pass.set_pipeline(&models(item).mesh[scene.cull as usize]);
                bind(&mut pass, item);
                for run in item.runs.iter().filter(|r| !r.hidden) {
                    pass.set_bind_group(1, run.group, &[]);
                    pass.set_bind_group(2, &picture.draws_group, &[run.at]);
                    pass.draw_indexed(run.range.clone(), 0, 0..item.count());
                }
            }
            if scene.wireframe {
                for item in &items {
                    pass.set_pipeline(&models(item).wire);
                    bind(&mut pass, item);
                    let Some(lines) = &item.mesh.lines else { continue };
                    pass.set_index_buffer(lines.slice(..), wgpu::IndexFormat::Uint32);
                    for run in item.runs.iter().filter(|r| !r.hidden) {
                        pass.set_bind_group(1, run.group, &[]);
                        pass.set_bind_group(2, &picture.draws_group, &[run.at]);
                        pass.draw_indexed(run.range.start * 2..run.range.end * 2, 0, 0..item.count());
                    }
                }
            }
            pass.set_pipeline(&pipelines.ground);
            pass.draw(0..3, 0..1);
        }

        mark!(self.profiler, encoder, "models");
        // Decals, over what the picture drew, read from its depth.
        let decal_draws: Vec<_> = scene
            .decals
            .iter()
            .filter(|d| d.instances.len() >= gpu::DECAL)
            .filter_map(|d| Some((d, &self.materials[self.materials.place(&d.material)?].group)))
            .collect();
        let decal_floats: Vec<f32> = decal_draws.iter().flat_map(|(d, _)| d.instances.iter().copied()).collect();
        if let Some(boxes) = picture.decals.write(device, queue, bytemuck::cast_slice(&decal_floats)) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("preview decals"),
                color_attachments: &[Some(targets.colour_attachment(None))],
                depth_stencil_attachment: Some(targets.depth_read_only()),
                ..Default::default()
            });
            pass.set_bind_group(0, &picture.frame_group, &[]);
            pass.set_bind_group(2, picture.inputs.as_ref().expect("made with the targets"), &[]);
            pass.set_vertex_buffer(0, boxes.slice(..));
            let mut first = 0;
            for (draw, group) in &decal_draws {
                let count = (draw.instances.len() / gpu::DECAL) as u32;
                pass.set_pipeline(&pipelines.decals[draw.multiply as usize]);
                pass.set_bind_group(1, *group, &[]);
                pass.draw(0..36, first..first + count);
                first += count;
            }
        }

        mark!(self.profiler, encoder, "decals");
        // Ambient occlusion from the depth, over what the picture and its decals drew, before the effects (which write no depth).
        if scene.lit && scene.lighting.is_some() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("preview occlusion"),
                color_attachments: &[Some(targets.colour_attachment(None))],
                ..Default::default()
            });
            pass.set_pipeline(&pipelines.occlusion);
            pass.set_bind_group(0, &picture.frame_group, &[]);
            pass.set_bind_group(1, picture.inputs.as_ref().expect("made with the targets"), &[]);
            pass.draw(0..3, 0..1);
        }

        mark!(self.profiler, encoder, "occlusion");
        'effects: {
            let Some(effects) = scene.effects.as_ref().filter(|e| !e.draws.is_empty()) else {
                break 'effects;
            };
            let cards = picture.cards.write(device, queue, bytemuck::cast_slice(&effects.vertices)).cloned();
            let instances = picture.instances.write(device, queue, bytemuck::cast_slice(&effects.instances)).cloned();
            let kept_models = effects.pool.as_ref().is_some_and(|p| p.models);
            if (!effects.instances.is_empty() || kept_models) && picture.models.as_ref().is_none_or(|m| !Arc::ptr_eq(&m.source, &effects.models)) {
                let mut data: Vec<f32> = Vec::new();
                let mut ranges = Vec::with_capacity(effects.models.len());
                for model in effects.models.iter() {
                    let start = (data.len() / CORNER) as u32;
                    for (k, (p, uv)) in model.corners.iter().enumerate() {
                        data.extend_from_slice(p);
                        data.extend_from_slice(uv);
                        data.extend_from_slice(&model.normals.get(k).copied().unwrap_or([0.0; 3]));
                    }
                    ranges.push(start..(data.len() / CORNER) as u32);
                }
                let corners = (!data.is_empty()).then(|| data_buffer(device, "preview effect models", bytemuck::cast_slice(&data), wgpu::BufferUsages::VERTEX));
                picture.models = Some(Models { source: effects.models.clone(), corners, ranges });
            }

            // Each draw that has what it draws from, with its settings at its own offset and its textures.
            // The particles the card flies: each flown to now, then all put in drawing order, before any is drawn.
            let particle_count = effects.particles.len() / PARTICLE;
            let flown = match pipelines.flight.as_ref() {
                Some(flight) if particle_count > 0 && effects.physics.len() >= PHYSICS && effects.draws.iter().any(|d| d.flown) => {
                    let (padded, step_bytes, step_count) = bitonic_steps(particle_count);
                    let (n, padded_bytes) = (particle_count as u64, padded as u64 * 4);
                    let particles = picture.flown.write(device, queue, bytemuck::cast_slice(&effects.particles)).cloned().expect("there are particles");
                    let physics = picture.physics.write(device, queue, bytemuck::cast_slice(&effects.physics)).cloned().expect("there is physics");
                    let flights = picture.flights.reserve(device, n * FLIGHT_STRIDE).clone();
                    let order = picture.order.reserve(device, padded_bytes).clone();
                    let step_buffer = picture.sort_steps.write(device, queue, &step_bytes).cloned().expect("at least one step");
                    let settings = FlightSettings { eye: with(scene.eye, effects.time), count: [particle_count as u32, 0, 0, 0] };
                    queue.write_buffer(&picture.flight_settings, 0, bytemuck::bytes_of(&settings));
                    let group = |layout: &wgpu::BindGroupLayout, first: wgpu::BindingResource, second: wgpu::BindingResource, third: wgpu::BindingResource, fourth: wgpu::BindingResource| {
                        let entries = [first, second, third, fourth].into_iter().enumerate().map(|(i, resource)| wgpu::BindGroupEntry { binding: i as u32, resource }).collect::<Vec<_>>();
                        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("preview particles"), layout, entries: &entries })
                    };
                    let flight_group = group(&flight.flight_layout, picture.flight_settings.as_entire_binding(), bound(&physics, (effects.physics.len() * 4) as u64), bound(&particles, n * PARTICLE as u64 * 4), bound(&flights, n * FLIGHT_STRIDE));
                    let order_group = group(&flight.order_layout, bound(&step_buffer, 16), bound(&particles, n * PARTICLE as u64 * 4), bound(&flights, n * FLIGHT_STRIDE), bound(&order, padded_bytes));
                    let workgroups = |count: usize| count.div_ceil(64) as u32;
                    {
                        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("preview particles"), timestamp_writes: None });
                        pass.set_pipeline(&flight.simulate);
                        pass.set_bind_group(0, &flight_group, &[]);
                        pass.dispatch_workgroups(workgroups(particle_count), 1, 1);
                        pass.set_pipeline(&flight.begin);
                        pass.set_bind_group(0, &order_group, &[0]);
                        pass.dispatch_workgroups(workgroups(padded), 1, 1);
                        pass.set_pipeline(&flight.sort);
                        for i in 0..step_count {
                            pass.set_bind_group(0, &order_group, &[(i as u64 * SORT_STRIDE) as u32]);
                            pass.dispatch_workgroups(workgroups(padded), 1, 1);
                        }
                    }
                    Some((flight, particles, flights, order, n, padded_bytes))
                }
                _ => None,
            };
            // The particles the card keeps: the slots that changed sent, all flown on and given their looks, then sorted.
            let kept = match (pipelines.flight.as_ref(), effects.pool.as_ref()) {
                (Some(flight), Some(pool)) if pool.slots > 0 && !pool.tables.is_empty() && pool.physics.len() >= PHYSICS && effects.draws.iter().any(|d| d.pooled) => {
                    use crate::ui::effects::pool::RECORD;
                    let n = pool.slots as u64;
                    let record_bytes = n * RECORD as u64 * 4;
                    let before = picture.pool_records.buffer.as_ref().map(|b| b.size());
                    let records = picture.pool_records.reserve(device, record_bytes).clone();
                    let regrown = before != Some(records.size());
                    let same_pool = picture.pool_known.is_some_and(|(id, _)| id == pool.id);
                    let states = picture.pool_states.reserve(device, n * FLIGHT_STRIDE).clone();
                    if !same_pool {
                        // Another pool's states could pass for this one's, generation for generation.
                        encoder.clear_buffer(&states, 0, None);
                        picture.pool_tables.write(device, queue, bytemuck::cast_slice(&pool.tables));
                        picture.pool_physics.write(device, queue, bytemuck::cast_slice(&pool.physics));
                    }
                    let follows = same_pool && picture.pool_known.is_some_and(|(_, version)| version + 1 == pool.version);
                    let all = &pool.records[..pool.slots * RECORD];
                    if pool.full || regrown || !follows {
                        queue.write_buffer(&records, 0, bytemuck::cast_slice(all));
                    } else {
                        // Each run of neighbouring slots that changed, in one write.
                        let mut i = 0;
                        while i < pool.dirty.len() {
                            let first = pool.dirty[i] as usize;
                            let mut last = first;
                            while i + 1 < pool.dirty.len() && pool.dirty[i + 1] as usize == last + 1 {
                                i += 1;
                                last += 1;
                            }
                            if last < pool.slots {
                                queue.write_buffer(&records, (first * RECORD * 4) as u64, bytemuck::cast_slice(&all[first * RECORD..(last + 1) * RECORD]));
                            }
                            i += 1;
                        }
                    }
                    picture.pool_known = Some((pool.id, pool.version));
                    let tables = picture.pool_tables.buffer.clone().expect("written with the pool");
                    let physics = picture.pool_physics.buffer.clone().expect("written with the pool");
                    let (padded, step_bytes, step_count) = bitonic_steps(pool.slots);
                    let padded_bytes = padded as u64 * 4;
                    let particles = picture.pool_particles.reserve(device, n * PARTICLE as u64 * 4).clone();
                    let flights = picture.pool_flights.reserve(device, n * FLIGHT_STRIDE).clone();
                    let order = picture.pool_order.reserve(device, padded_bytes).clone();
                    let step_buffer = picture.pool_steps.write(device, queue, &step_bytes).cloned().expect("at least one step");
                    let ground = &scene.ground;
                    let unit = |v: [f32; 3]| {
                        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
                        [v[0] / l, v[1] / l, v[2] / l, 0.0]
                    };
                    let emitters = (pool.physics.len() / PHYSICS) as u32;
                    let settings = PoolSettings { eye: with(scene.eye, pool.time), count: [pool.slots as u32, emitters, 0, 0], right: unit(ground.across), up: unit(ground.rise), ahead: unit(ground.ray) };
                    queue.write_buffer(&picture.pool_settings, 0, bytemuck::bytes_of(&settings));
                    let holds = picture.pool_holds.write(device, queue, bytemuck::cast_slice(&pool.holds)).cloned().expect("an emitter at least");
                    let instance_bytes = n * INSTANCE as u64 * 4;
                    let instances = pool.models.then(|| picture.pool_instances.reserve(device, instance_bytes).clone());
                    let renders = picture.pool_renders.reserve(device, n * graph_draw::RENDER_BYTES).clone();
                    let engine = picture.pool_engine.reserve(device, n * graph_draw::ENGINE_PARTICLE_BYTES).clone();
                    let entries = [
                        picture.pool_settings.as_entire_binding(),
                        bound(&physics, (pool.physics.len() * 4) as u64),
                        bound(&records, record_bytes),
                        bound(&states, n * FLIGHT_STRIDE),
                        bound(&tables, (pool.tables.len() * 4) as u64),
                        bound(&particles, n * PARTICLE as u64 * 4),
                        bound(&flights, n * FLIGHT_STRIDE),
                        bound(&holds, (pool.holds.len() * 4) as u64),
                    ];
                    let mut entries: Vec<wgpu::BindGroupEntry> = entries.into_iter().enumerate().map(|(i, resource)| wgpu::BindGroupEntry { binding: i as u32, resource }).collect();
                    entries.push(wgpu::BindGroupEntry { binding: 10, resource: bound(&renders, n * graph_draw::RENDER_BYTES) });
                    entries.push(wgpu::BindGroupEntry { binding: 11, resource: bound(&engine, n * graph_draw::ENGINE_PARTICLE_BYTES) });
                    let lay_group = instances.as_ref().map(|instances| {
                        let entries = [
                            (0, picture.pool_settings.as_entire_binding()),
                            (2, bound(&records, record_bytes)),
                            (4, bound(&tables, (pool.tables.len() * 4) as u64)),
                            (5, bound(&particles, n * PARTICLE as u64 * 4)),
                            (6, bound(&flights, n * FLIGHT_STRIDE)),
                            (8, bound(&order, padded_bytes)),
                            (9, bound(instances, instance_bytes)),
                            (10, bound(&renders, n * graph_draw::RENDER_BYTES)),
                        ];
                        let entries: Vec<wgpu::BindGroupEntry> = entries.into_iter().map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource }).collect();
                        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("preview particle models"), layout: &flight.lay_layout, entries: &entries })
                    });
                    let pool_group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("preview particle pool"), layout: &flight.pool_layout, entries: &entries });
                    let order_entries = [bound(&step_buffer, 16), bound(&particles, n * PARTICLE as u64 * 4), bound(&flights, n * FLIGHT_STRIDE), bound(&order, padded_bytes)];
                    let order_entries: Vec<wgpu::BindGroupEntry> = order_entries.into_iter().enumerate().map(|(i, resource)| wgpu::BindGroupEntry { binding: i as u32, resource }).collect();
                    let order_group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("preview kept order"), layout: &flight.order_layout, entries: &order_entries });
                    let workgroups = |count: usize| count.div_ceil(64) as u32;
                    {
                        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("preview kept particles"), timestamp_writes: None });
                        pass.set_pipeline(&flight.advance);
                        pass.set_bind_group(0, &pool_group, &[]);
                        pass.dispatch_workgroups(workgroups(pool.slots), 1, 1);
                        pass.set_pipeline(&flight.begin);
                        pass.set_bind_group(0, &order_group, &[0]);
                        pass.dispatch_workgroups(workgroups(padded), 1, 1);
                        pass.set_pipeline(&flight.sort);
                        for i in 0..step_count {
                            pass.set_bind_group(0, &order_group, &[(i as u64 * SORT_STRIDE) as u32]);
                            pass.dispatch_workgroups(workgroups(padded), 1, 1);
                        }
                        if let Some(lay_group) = &lay_group {
                            pass.set_pipeline(&flight.lay);
                            pass.set_bind_group(0, lay_group, &[]);
                            pass.dispatch_workgroups(workgroups(pool.slots), 1, 1);
                        }
                    }
                    Some((flight, particles, flights, order, n, padded_bytes, instances, renders, engine))
                }
                _ => None,
            };
            mark!(self.profiler, encoder, "particle flight and sort");
            let card_count = effects.vertices.len() / VERTEX;
            let instance_count = effects.instances.len() / INSTANCE;
            let mut settings = Vec::new();
            let mut planned = Vec::new();
            for (draw, units) in effects.draws.iter().zip(&effect_units) {
                let what = match draw.model {
                    _ if draw.flown => flown.as_ref().filter(|_| draw.count > 0 && draw.first + draw.count <= particle_count).map(|_| None),
                    _ if draw.pooled => kept.as_ref().filter(|k| draw.count > 0 && (draw.first + draw.count) as u64 <= k.4).and_then(|k| match draw.model {
                        None => Some(None),
                        Some(model) => {
                            let models = picture.models.as_ref().filter(|m| m.corners.is_some() && k.6.is_some());
                            models.and_then(|m| m.ranges.get(model)).filter(|r| !r.is_empty()).map(|r| Some(r.clone()))
                        }
                    }),
                    None if cards.is_some() && draw.count > 0 && draw.first + draw.count <= card_count => Some(None),
                    Some(model) if instances.is_some() && draw.count > 0 && draw.first + draw.count <= instance_count => {
                        let models = picture.models.as_ref();
                        models.filter(|m| m.corners.is_some()).and_then(|m| m.ranges.get(model)).filter(|r| !r.is_empty()).map(|r| Some(r.clone()))
                    }
                    _ => None,
                };
                let Some(corners) = what else { continue };
                let loaded: [bool; MAX_LAYERS] = std::array::from_fn(|i| units[i].is_some());
                let mut views: Vec<&wgpu::TextureView> = (0..MAX_LAYERS).filter_map(|i| units[i].as_ref()).take(MAX_TEXTURES).collect();
                views.resize(4, &pipelines.white);
                let group = material_group(device, &pipelines.material_layout, &pipelines.material_sampler, [views[0], views[1], views[2], views[3]]);
                let uniform = EffectUniform::new(draw, &loaded, effects, scene, size);
                let at = settings.len();
                settings.resize(at + EFFECT_STRIDE as usize, 0u8);
                settings[at..at + std::mem::size_of::<EffectUniform>()].copy_from_slice(bytemuck::bytes_of(&uniform));
                planned.push((draw, corners, group, at as u32));
            }
            let Some(settings_buffer) = picture.effect_settings.write(device, queue, &settings).cloned() else {
                break 'effects;
            };
            let settings_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("preview effect settings"),
                layout: &pipelines.effect_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &settings_buffer, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<EffectUniform>() as u64) }),
                }],
            });
            let cards_group = |flight: &FlightPipelines, particles: &wgpu::Buffer, flights: &wgpu::Buffer, order: &wgpu::Buffer, n: u64, padded_bytes: u64| {
                let entries = [
                    wgpu::BindGroupEntry { binding: 0, resource: bound(&settings_buffer, std::mem::size_of::<EffectUniform>() as u64) },
                    wgpu::BindGroupEntry { binding: 1, resource: bound(particles, n * PARTICLE as u64 * 4) },
                    wgpu::BindGroupEntry { binding: 2, resource: bound(flights, n * FLIGHT_STRIDE) },
                    wgpu::BindGroupEntry { binding: 3, resource: bound(order, padded_bytes) },
                ];
                device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("preview flown cards"), layout: &flight.cards_layout, entries: &entries })
            };
            let flown_group = flown.as_ref().map(|t| (t.0, cards_group(t.0, &t.1, &t.2, &t.3, t.4, t.5)));
            let kept_group = kept.as_ref().map(|t| (t.0, cards_group(t.0, &t.1, &t.2, &t.3, t.4, t.5)));
            let kept_instances = kept.as_ref().and_then(|t| t.6.as_ref());
            // The kept card runs whose material was compiled from the game's graphs, drawn by it rather than as cards:
            // by their settings' offset, the material and its group, and where their own settings start.
            let mut graph_draws: HashMap<u32, (Arc<crate::ui::effects::graph::Built>, wgpu::BindGroup, u32)> = HashMap::new();
            let mut graph_particles = None;
            if let Some(k) = kept.as_ref() {
                let now = effects.pool.as_ref().map_or(effects.time, |p| p.time);
                let mut bytes: Vec<u8> = Vec::new();
                for (draw, _, _, at) in &planned {
                    let Some(shader) = draw.look.shader.as_ref().filter(|_| draw.pooled) else { continue };
                    let graphs = self.graphs.get_or_insert_with(|| graph_draw::Graphs::new(device, queue, self.samples));
                    if graphs.material(device, &pipelines.frame_layout, &shader.0).is_err() {
                        continue;
                    }
                    let engine = wgpu::BufferBinding { buffer: &k.8, offset: 0, size: wgpu::BufferSize::new(k.4 * graph_draw::ENGINE_PARTICLE_BYTES) };
                    let Some(group) = graphs.group(device, queue, &shader.0, &draw.shader_textures, Some(engine)) else { continue };
                    let offset = bytes.len() as u32;
                    bytes.resize(bytes.len() + graph_draw::DRAW_STRIDE as usize, 0);
                    let values = [now, blend_mode(draw) as f32, graph_draw::debug(), draw.first as f32];
                    bytes[offset as usize..offset as usize + 16].copy_from_slice(bytemuck::cast_slice(&values));
                    graph_draws.insert(*at, (shader.0.clone(), group, offset));
                }
                if let (Some(graphs), Some(buffer)) = (self.graphs.as_ref(), picture.graph_settings.write(device, queue, &bytes).cloned()) {
                    let entries = [
                        wgpu::BindGroupEntry { binding: 0, resource: bound(&k.7, k.4 * graph_draw::RENDER_BYTES) },
                        wgpu::BindGroupEntry { binding: 1, resource: bound(&k.3, k.5) },
                        wgpu::BindGroupEntry { binding: 2, resource: bound(&buffer, 16) },
                    ];
                    graph_particles = Some(device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("preview compiled particles"), layout: &graphs.particles_layout, entries: &entries }));
                }
            }
            let inputs = picture.inputs.as_ref().expect("made with the targets");
            let corners = picture.models.as_ref().and_then(|m| m.corners.as_ref());

            // The big kept cards first, at half size, to be laid over the picture once the rest are drawn.
            let low = |d: &gpu::EffectDraw| d.low && d.pooled && d.model.is_none() && d.look.bend.is_none() && d.look.shader.is_none();
            let composite = match &kept_group {
                Some((flight, cards_group)) if planned.iter().any(|(d, ..)| low(d)) => {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("preview effects at half size"), color_attachments: &[Some(targets.low_attachment())], ..Default::default() });
                    pass.set_bind_group(0, &picture.frame_group, &[]);
                    pass.set_bind_group(3, inputs, &[]);
                    for (draw, _, group, at) in planned.iter().filter(|(d, ..)| low(d)) {
                        pass.set_pipeline(&flight.low_cards[blend_mode(draw)]);
                        pass.set_bind_group(1, group, &[]);
                        pass.set_bind_group(2, cards_group, &[*at]);
                        let (first, count) = (draw.first as u32 * 6, draw.count as u32 * 6);
                        pass.draw(first..first + count, 0..1);
                    }
                    let screen = [size[0] as f32, size[1] as f32, scene.depth_range[0], scene.depth_range[1]];
                    queue.write_buffer(&picture.composite_settings, 0, bytemuck::cast_slice(&screen));
                    let entries = [
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&targets.low) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&targets.depth) },
                        wgpu::BindGroupEntry { binding: 2, resource: picture.composite_settings.as_entire_binding() },
                    ];
                    Some((*flight, device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("preview effects composite"), layout: &flight.composite_layout, entries: &entries })))
                }
                _ => None,
            };
            mark!(self.profiler, encoder, "effects at half size");

            // Haze comes last, over a copy of everything drawn before it.
            for bending in [false, true] {
                if bending {
                    mark!(self.profiler, encoder, "effects");
                }
                let these: Vec<_> = planned.iter().filter(|(d, ..)| d.look.bend.is_some() == bending && !(composite.is_some() && low(d))).collect();
                if these.is_empty() && (bending || composite.is_none()) {
                    continue;
                }
                if bending {
                    targets.copy_behind(encoder);
                }
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(if bending { "preview haze" } else { "preview effects" }),
                    color_attachments: &[Some(targets.colour_attachment(None))],
                    depth_stencil_attachment: Some(targets.depth_read_only()),
                    ..Default::default()
                });
                pass.set_bind_group(0, &picture.frame_group, &[]);
                pass.set_bind_group(3, inputs, &[]);
                for (draw, range, group, at) in these {
                    if graph_draw::only().is_some_and(|only| !draw.look.shader.as_ref().is_some_and(|s| s.0.path.contains(only))) {
                        continue;
                    }
                    // Drawn by the material's own compiled shader, when it could be made for this kind of particle.
                    let compiled = (graph_draws.get(at), graph_particles.as_ref(), self.graphs.as_ref());
                    if let (Some((built, material_group, offset)), Some(particles), Some(graphs)) = compiled {
                        if let Some(pipeline) = graphs.pipeline(built, blend_mode(draw), draw.model.is_some()) {
                            let drawn = match (draw.model, range, kept_instances, corners) {
                                (None, ..) => true,
                                (Some(_), Some(_), Some(_), Some(_)) => true,
                                _ => false,
                            };
                            if drawn {
                                pass.set_pipeline(pipeline);
                                pass.set_bind_group(1, particles, &[*offset]);
                                pass.set_bind_group(2, material_group, &[]);
                                if let (Some(_), Some(range), Some(instances), Some(corners)) = (draw.model, range, kept_instances, corners) {
                                    pass.set_vertex_buffer(0, corners.slice(..));
                                    pass.set_vertex_buffer(1, instances.slice((draw.first * INSTANCE * 4) as u64..));
                                    pass.draw(range.clone(), 0..draw.count as u32);
                                } else {
                                    let (first, count) = (draw.first as u32 * 6, draw.count as u32 * 6);
                                    pass.draw(first..first + count, 0..1);
                                }
                                // The next draw's pipeline layout has the other draws' groups again.
                                pass.set_bind_group(0, &picture.frame_group, &[]);
                                pass.set_bind_group(3, inputs, &[]);
                                continue;
                            }
                        }
                    }
                    if draw.pooled && draw.model.is_some() {
                        let (Some(range), Some(instances), Some(corners)) = (range, kept_instances, corners) else { continue };
                        pass.set_pipeline(&pipelines.effects[1][blend_mode(draw)]);
                        pass.set_bind_group(1, group, &[]);
                        pass.set_bind_group(2, &settings_group, &[*at]);
                        pass.set_vertex_buffer(0, corners.slice(..));
                        pass.set_vertex_buffer(1, instances.slice((draw.first * INSTANCE * 4) as u64..));
                        pass.draw(range.clone(), 0..draw.count as u32);
                        continue;
                    }
                    if draw.flown || draw.pooled {
                        let Some((flight, cards_group)) = (if draw.pooled { &kept_group } else { &flown_group }) else { continue };
                        pass.set_pipeline(&flight.cards[blend_mode(draw)]);
                        pass.set_bind_group(1, group, &[]);
                        pass.set_bind_group(2, cards_group, &[*at]);
                        let (first, count) = (draw.first as u32 * 6, draw.count as u32 * 6);
                        pass.draw(first..first + count, 0..1);
                        continue;
                    }
                    pass.set_pipeline(&pipelines.effects[range.is_some() as usize][blend_mode(draw)]);
                    pass.set_bind_group(1, group, &[]);
                    pass.set_bind_group(2, &settings_group, &[*at]);
                    let (first, count) = (draw.first as u32, draw.count as u32);
                    match (range, &cards, &instances, corners) {
                        (None, Some(cards), _, _) => {
                            pass.set_vertex_buffer(0, cards.slice(..));
                            pass.draw(first..first + count, 0..1);
                        }
                        (Some(range), _, Some(instances), Some(corners)) => {
                            pass.set_vertex_buffer(0, corners.slice(..));
                            pass.set_vertex_buffer(1, instances.slice((draw.first * INSTANCE * 4) as u64..));
                            pass.draw(range.clone(), 0..count);
                        }
                        _ => {}
                    }
                }
                if let (false, Some((flight, group))) = (bending, &composite) {
                    pass.set_pipeline(&flight.composite);
                    pass.set_bind_group(0, group, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
        }

        mark!(self.profiler, encoder, "haze");
        // The reference balls, over everything the picture drew and before the bloom, so they glow as the model does.
        if scene.probe[2] > 0.0 {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("preview probe"),
                color_attachments: &[Some(targets.colour_attachment(None))],
                ..Default::default()
            });
            pass.set_pipeline(&pipelines.probe);
            pass.set_bind_group(0, &picture.frame_group, &[]);
            pass.draw(0..3, 0..1);
        }
        // The bloom's chain from the finished picture, for `present` to gather.
        if scene.lighting.is_some() {
            if let Some(steps) = picture.bloom_groups.as_ref().filter(|_| scene.bloom) {
                for step in steps {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("preview bloom"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &step.into, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                        ..Default::default()
                    });
                    pass.set_pipeline(&pipelines.bloom[step.pipeline]);
                    pass.set_bind_group(0, &step.group, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
        }
        mark!(self.profiler, encoder, "bloom");
        if let Some(profiler) = self.profiler.as_mut() {
            profiler.finish(encoder, self.pass);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::effects::look::Look;
    use crate::ui::mesh_preview::{empty, gpu::Draw, navigate, Camera};

    /// A device of the machine's graphics card, made the way eframe makes the window's.
    fn render_state() -> Option<egui_wgpu::RenderState> {
        render_state_with(|_| wgpu::Features::empty())
    }

    /// `render_state`, asking for the features `features` picks from what the adapter has.
    fn render_state_with(features: impl Fn(&wgpu::Adapter) -> wgpu::Features) -> Option<egui_wgpu::RenderState> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        let descriptor = wgpu::DeviceDescriptor { required_features: features(&adapter), required_limits: render::device_limits(&adapter), ..Default::default() };
        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor)).ok()?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer = egui_wgpu::Renderer::new(&device, format, Default::default());
        Some(egui_wgpu::RenderState { adapter, available_adapters: Vec::new(), instance, device, queue, target_format: format, renderer: Arc::new(egui::mutex::RwLock::new(renderer)) })
    }

    const WIDTH: u32 = 128;
    const HEIGHT: u32 = 96;

    /// A picture read back as egui's frame would get it, RGBA by row.
    struct Shot(Vec<u8>);

    impl Shot {
        fn at(&self, x: u32, y: u32) -> [u8; 4] {
            let i = ((y * WIDTH + x) * 4) as usize;
            [self.0[i], self.0[i + 1], self.0[i + 2], self.0[i + 3]]
        }
    }

    /// A card of two triangles over the square's middle, nearer the camera, coloured `colour`.
    fn card(cam: &Camera, colour: [f32; 4]) -> EffectScene {
        card_with(cam, colour, Blend::Additive, Look::default())
    }

    fn card_with(cam: &Camera, colour: [f32; 4], blend: Blend, look: Look) -> EffectScene {
        let near = |a: f32, b: f32| [0, 1, 2].map(|k| cam.right[k] * a + cam.up[k] * b - cam.fwd[k]);
        let mut vertices = Vec::new();
        for (a, b, u, v) in [(-1.0, -1.0, 0.0, 1.0), (1.0, -1.0, 1.0, 1.0), (1.0, 1.0, 1.0, 0.0), (-1.0, -1.0, 0.0, 1.0), (1.0, 1.0, 1.0, 0.0), (-1.0, 1.0, 0.0, 0.0)] {
            vertices.extend_from_slice(&near(a, b));
            vertices.extend_from_slice(&[u, v]);
            vertices.extend_from_slice(&colour);
            // Full life, the first seed, no atlas cell, newly born.
            vertices.extend_from_slice(&[1.0, 0.0, -1.0, 0.0]);
        }
        assert_eq!(vertices.len(), 6 * VERTEX);
        let draw = gpu::EffectDraw { first: 0, count: 6, model: None, flown: false, pooled: false, low: false, blend, look, cells: [1.0, 1.0], textures: Vec::new(), shader_textures: Vec::new() };
        EffectScene { vertices, instances: Vec::new(), particles: Vec::new(), physics: Vec::new(), models: Arc::from(Vec::new()), draws: vec![draw], time: 0.0, pool: None }
    }

    /// Draws a red square facing the camera, with its wireframe and effects if asked for, and reads back what egui's frame would get.
    /// The floor is left out (its level NaN, which no ray meets) so the backdrop shows around the square.
    fn shoot(state: &egui_wgpu::RenderState, wireframe: bool, effects: impl FnOnce(&Camera) -> Option<EffectScene>, name: &str) -> Shot {
        shoot_with(state, wireframe, effects, None, None, &|_| Vec::new(), &|_| Vec::new(), None, name)
    }

    /// `shoot`, with the square drawn in `material`, and bound to bone 1 of `skinning` when given: moved by the card
    /// when its flag is set, by the processor otherwise.
    fn shoot_with(
        state: &egui_wgpu::RenderState,
        wireframe: bool,
        effects: impl FnOnce(&Camera) -> Option<EffectScene>,
        material: Option<Arc<Material>>,
        skinning: Option<(&dyn Fn(&Camera) -> Vec<crate::parsers::model::pose::Mat4>, bool)>,
        copies: &dyn Fn(&Camera) -> Vec<Mat4>,
        decals: &dyn Fn(&Camera) -> Vec<gpu::DecalDraw>,
        lighting: Option<Arc<Lighting>>,
        name: &str,
    ) -> Shot {
        let (width, height) = (WIDTH, HEIGHT);
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height as f32));
        let cam = Camera::orbit(&navigate::Pose::default(), true, [0.0; 3], 10.0, rect);
        let corner = |a: f32, b: f32| [0, 1, 2].map(|k| cam.right[k] * a + cam.up[k] * b);
        let mut mesh = empty();
        mesh.positions = vec![corner(-2.0, -2.0), corner(2.0, -2.0), corner(2.0, 2.0), corner(-2.0, 2.0)];
        mesh.normals = vec![cam.fwd.map(|v| -v); 4];
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        if skinning.is_some() {
            mesh.skin = vec![([1, 0, 0, 0], [255, 0, 0, 0]); 4];
        }
        let mesh = mesh.finish();
        let bones = skinning.as_ref().map(|(bones, _)| bones(&cam));
        let on_card = skinning.as_ref().is_some_and(|(_, card)| *card);
        let posed = bones.as_ref().filter(|_| !on_card).map(|bones| mesh.posed(bones));
        let (positions, normals, tangents) = match &posed {
            Some(p) => (&p.positions[..], &p.normals[..], &p.tangents[..]),
            None => (&mesh.positions[..], &mesh.normals[..], &mesh.tangents[..]),
        };
        let key = super::super::norm([0, 1, 2].map(|k| -cam.fwd[k] + cam.up[k] * 0.5));
        // A green square half a unit across, drawn at each of `copies`.
        let mut small = empty();
        small.positions = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(a, b)| corner(a, b)).to_vec();
        small.normals = vec![cam.fwd.map(|v| -v); 4];
        small.indices = vec![0, 1, 2, 0, 2, 3];
        let small = small.finish();
        let placed = copies(&cam);
        let extras = if placed.is_empty() {
            Vec::new()
        } else {
            vec![gpu::Extra { mesh: &small, draws: vec![Draw { first: 0, count: 6, material: None, tint: [0.1, 0.9, 0.1], darkest: 0.3, hidden: false }], placed: &placed }]
        };
        let view = gpu::View {
            mesh: &mesh,
            positions,
            normals,
            tangents,
            pose: if on_card { gpu::BIND_POSE } else { 1 },
            draws: vec![Draw { first: 0, count: 6, material, tint: [0.9, 0.1, 0.1], darkest: 0.3, hidden: false }],
            cam: &cam,
            rect,
            lit: true,
            cull: false,
            wireframe,
            dark: true,
            key,
            fill: cam.right,
            up: [0.0, 0.0, -1.0],
            flat_light: key,
            centre: [0.0; 3],
            target: [0.0; 3],
            radius: 3.0,
            reach: 3.0,
            z_up: true,
            floor: f32::NAN,
            step: 1.0,
            line: egui::Color32::GRAY,
            effects: effects(&cam),
            skinning: bones.as_deref().filter(|_| on_card),
            extras,
            decals: decals(&cam),
            lighting,
        };
        let scene = gpu::scene(view, |_| None);
        Shot(capture(state, &scene, [width, height], name))
    }

    /// Draws `scene` off screen as the paint callback would, copies it into a frame of egui's format, and reads it back
    /// (RGBA by row), saving it as `%TEMP%\ggpk_wgpu_<name>.png`.
    fn capture(state: &egui_wgpu::RenderState, scene: &Scene, size: [u32; 2], name: &str) -> Vec<u8> {
        let mut preview = Preview::new(state, Status::default());
        capture_on(state, &mut preview, scene, size, name)
    }

    /// `capture` with a preview kept from picture to picture, as the window keeps its own.
    fn capture_on(state: &egui_wgpu::RenderState, preview: &mut Preview, scene: &Scene, [width, height]: [u32; 2], name: &str) -> Vec<u8> {
        let status = preview.status.clone();
        if let Err(problem) = &preview.pipelines {
            panic!("{}", problem);
        }
        let device = &state.device;
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: state.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (width * height * 4) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut encoder = device.create_command_encoder(&Default::default());
        let slot = preview.slot_for(1);
        preview.render(device, &state.queue, &mut encoder, slot, [width, height], scene).unwrap();
        {
            let view = output.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::GREEN), store: wgpu::StoreOp::Store } })],
                ..Default::default()
            });
            let pipelines = preview.pipelines.as_ref().unwrap();
            pass.set_pipeline(&pipelines.present);
            pass.set_bind_group(0, preview.slots[slot].present.as_ref().unwrap(), &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &output, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(height) } },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        state.queue.submit([encoder.finish()]);
        if let Some(error) = pollster::block_on(scope.pop()) {
            panic!("{}", error);
        }
        readback.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("the picture could not be read back"));
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = readback.slice(..).get_mapped_range().unwrap().to_vec();
        let file = std::env::temp_dir().join(format!("ggpk_wgpu_{name}.png"));
        image::RgbaImage::from_raw(width, height, pixels.clone()).unwrap().save(&file).unwrap();
        eprintln!("picture: {}", file.display());
        assert!(lock(&status).failed.is_none());
        pixels
    }

    #[test]
    #[ignore = "needs PoE2 and a graphics card"]
    fn graphics_lab_buckler_outputs() {
        let state = render_state().expect("native GPU");
        let mut scene = super::super::lab::buckler_scene();
        let mut images = Vec::new();
        for mode in [0, 1, 3, 4, 9, 11] {
            scene.diagnostic = mode;
            let pixels = capture(&state, &scene, [512, 512], &format!("lab_{mode}"));
            assert!(images.iter().all(|previous| previous != &pixels), "duplicate view {mode}");
            images.push(pixels);
        }
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn a_square_draws_over_the_backdrop() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let shot = shoot(&state, false, |_| None, "preview");
        let middle = shot.at(WIDTH / 2, HEIGHT / 2);
        // Lit head-on, red at 0.9 runs into the shoulder while green and blue at 0.1 come out near half on screen.
        assert!(middle[0] > 200 && middle[0] > middle[1] + 80 && middle[1].abs_diff(middle[2]) < 8, "the square's middle is {:?}, not red", middle);
        let top = shot.at(2, 2);
        // The dark backdrop's top, as the OpenGL preview showed it: (0.125, 0.13, 0.165) on screen.
        assert!(top.iter().take(3).zip([32, 33, 42]).all(|(got, want)| got.abs_diff(want) <= 3), "the backdrop's top is {:?}", top);
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn the_wireframe_draws_the_edges_only() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let plain = shoot(&state, false, |_| None, "plain");
        let wire = shoot(&state, true, |_| None, "wireframe");
        let changed = plain.0.chunks(4).zip(wire.0.chunks(4)).filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 6)).count();
        let total = (WIDTH * HEIGHT) as usize;
        // Five edges of the two triangles: some pixels, but far from the whole square.
        assert!(changed > 40 && changed < total / 8, "{} of {} pixels changed", changed, total);
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn an_additive_card_brightens_what_it_covers() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let plain = shoot(&state, false, |_| None, "plain");
        let lit = shoot(&state, false, |cam| Some(card(cam, [0.0, 1.0, 0.0, 1.0])), "effect");
        let (before, after) = (plain.at(WIDTH / 2, HEIGHT / 2), lit.at(WIDTH / 2, HEIGHT / 2));
        assert!(after[1] > before[1] + 40 && after[0] >= before[0].saturating_sub(2), "the middle went from {:?} to {:?}", before, after);
        // Away from the card the picture is as it was.
        assert_eq!(plain.at(2, 2), lit.at(2, 2));
    }


    /// A soft card reads the depth it is tested against, and haze reads the picture behind it; both must pass validation.
    /// One particle for the card to fly: born at `start`, sent at `launch`, `age` seconds ago, a camera-facing card `half` across.
    fn particle(start: [f32; 3], launch: [f32; 3], age: f32, half: f32, colour: [f32; 4]) -> Vec<f32> {
        let mut p = vec![start[0], start[1], start[2], age, launch[0], launch[1], launch[2], 0.0, half, half, 0.0, 0.0];
        p.extend_from_slice(&colour);
        p.extend_from_slice(&[1.0, 0.5, -1.0, 0.0]);
        p.extend_from_slice(&[0.0; 4]);
        assert_eq!(p.len(), PARTICLE);
        p
    }

    fn flown(particles: Vec<f32>, accel: [f32; 3], blend: Blend) -> EffectScene {
        let count = particles.len() / PARTICLE;
        let physics = vec![accel[0], accel[1], accel[2], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let draw = gpu::EffectDraw { first: 0, count, model: None, flown: true, pooled: false, low: false, blend, look: Look { lit: false, ..Look::default() }, cells: [1.0, 1.0], textures: Vec::new(), shader_textures: Vec::new() };
        EffectScene { vertices: Vec::new(), instances: Vec::new(), particles, physics, models: Arc::from(Vec::new()), draws: vec![draw], time: 5.0, pool: None }
    }

    fn device_flies(state: &egui_wgpu::RenderState) -> bool {
        let flies = Pipelines::new(state, 1).is_ok_and(|p| p.flight.is_some());
        if !flies {
            eprintln!("this card does not fly particles; skipped");
        }
        flies
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn the_card_flies_a_particle_where_its_launch_and_pull_take_it() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        if !device_flies(&state) {
            return;
        }
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH as f32, HEIGHT as f32));
        let cam = Camera::orbit(&navigate::Pose::default(), true, [0.0; 3], 10.0, rect);
        let at = |cam: &Camera, side: f32, rise: f32| [0, 1, 2].map(|k| cam.right[k] * side + cam.up[k] * rise - cam.fwd[k]);
        // Sent right at 2 a second and pulled up at 1.2 a second squared, for 1.5 seconds: 3 across and 1.35 up.
        let scene = |cam: &Camera| {
            let launch = cam.right.map(|v| v * 2.0);
            Some(flown(particle(at(cam, -1.5, -0.5), launch, 1.5, 0.3, [0.0, 1.0, 0.0, 1.0]), cam.up.map(|v| v * 1.2), Blend::Additive))
        };
        let plain = shoot(&state, false, |_| None, "flown_plain");
        let shot = shoot(&state, false, scene, "flown");
        let pixel = |shot: &Shot, p: [f32; 3]| {
            let (screen, _) = cam.project(p).expect("in front of the camera");
            shot.at(screen.x as u32, screen.y as u32)
        };
        let (landed, before) = (pixel(&shot, at(&cam, 1.5, 0.85)), pixel(&plain, at(&cam, 1.5, 0.85)));
        assert!(landed[1] > before[1] + 40, "where it should land is {:?}, without it {:?}", landed, before);
        assert_eq!(pixel(&shot, at(&cam, -1.5, -0.5)), pixel(&plain, at(&cam, -1.5, -0.5)), "it stayed where it was born");
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn the_card_draws_blended_particles_farthest_first() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        if !device_flies(&state) {
            return;
        }
        // The near red card comes first and the far green one last: drawn as they come the green would cover the red.
        let scene = |cam: &Camera| {
            let near = cam.fwd.map(|v| -v * 2.0);
            let far = cam.fwd.map(|v| -v * 0.5);
            let mut both = particle(near, [0.0; 3], 0.0, 0.8, [1.0, 0.0, 0.0, 1.0]);
            both.extend(particle(far, [0.0; 3], 0.0, 0.8, [0.0, 1.0, 0.0, 1.0]));
            Some(flown(both, [0.0; 3], Blend::Alpha))
        };
        let shot = shoot(&state, false, scene, "flown_sorted");
        let middle = shot.at(WIDTH / 2, HEIGHT / 2);
        assert!(middle[0] > middle[1] + 80, "the middle is {:?}: the far card was drawn over the near one", middle);
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn a_lit_card_takes_the_light_and_its_darkening() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let shot = |look: Look, name| shoot(&state, false, |cam| Some(card_with(cam, [0.2, 0.2, 0.2, 1.0], Blend::Alpha, look)), name);
        let unlit = shot(Look { lit: false, ..Look::default() }, "card_unlit").at(WIDTH / 2, HEIGHT / 2);
        let lit = shot(Look::default(), "card_lit").at(WIDTH / 2, HEIGHT / 2);
        let dark = shot(Look { darken: [1.0, 0.1], ..Look::default() }, "card_darkened").at(WIDTH / 2, HEIGHT / 2);
        // The key light falls nearly head-on, so the lit card is brighter than its albedo alone, and darkened far darker.
        assert!(lit[1] > unlit[1] + 30, "lit {:?}, unlit {:?}", lit, unlit);
        assert!(dark[1] + 40 < unlit[1], "darkened {:?}, unlit {:?}", dark, unlit);
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn soft_cards_and_haze_draw_without_errors() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let plain = shoot(&state, false, |_| None, "plain");
        let hazy = shoot(
            &state,
            false,
            |cam| {
                let mut soft = card(cam, [0.0, 1.0, 0.0, 1.0]);
                soft.draws[0].look.soft_particle = Some([0.5, 0.5, 1.0]);
                let mut haze = card(cam, [1.0, 1.0, 1.0, 1.0]);
                haze.draws[0].look.bend = Some(Bend::Blur(4.0));
                haze.draws[0].first = 6;
                soft.vertices.extend_from_slice(&haze.vertices);
                soft.draws.push(haze.draws.remove(0));
                Some(soft)
            },
            "haze",
        );
        assert_eq!(plain.at(2, 2), hazy.at(2, 2));
    }


    /// A white colour map that is all metal leaves no diffuse light: what shows is the sky's reflection, tinted by the colour,
    /// so the red square turns from red to a dim, even colour.
    #[test]
    #[ignore = "needs a graphics card"]
    fn a_metal_material_reflects_rather_than_diffuses() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let material = |metal: bool| {
            let shading = crate::ui::material_viewer::Shading { metal_in_alpha: metal, ..Default::default() };
            let colour = Arc::new(MeshTexture::new(&image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 255, 255, 255]))));
            let surface = Arc::new(MeshTexture::new(&image::RgbaImage::from_pixel(4, 4, image::Rgba([128, 128, 255, 200]))));
            Some(Arc::new(Material { colour: Some(colour), surface: Some((surface, SurfaceMap::NormalGlossAo)), glow: None, shading, hidden: false }))
        };
        let plastic = shoot_with(&state, false, |_| None, material(false), None, &|_| Vec::new(), &|_| Vec::new(), None, "plastic");
        let metal = shoot_with(&state, false, |_| None, material(true), None, &|_| Vec::new(), &|_| Vec::new(), None, "metal");
        let (p, m) = (plastic.at(WIDTH / 2, HEIGHT / 2), metal.at(WIDTH / 2, HEIGHT / 2));
        assert!(p[0] > 200 && p[0] > p[1] + 80, "the plastic square's middle is {:?}", p);
        assert!(m[0] < p[0] - 40, "the metal square's middle is {:?}, the plastic one's {:?}", m, p);
        assert_eq!(plastic.at(2, 2), metal.at(2, 2));
    }


    /// A decal box around the red square's middle, two units across, lays its texture on the square there and nowhere else:
    /// over it by its alpha, or multiplying it, and the same with its axes mirrored or around the camera; and a box that misses the square lays nothing.
    #[test]
    #[ignore = "needs a graphics card"]
    fn a_decal_lies_on_what_its_box_takes_in() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let green = |alpha: u8| {
            let colour = Arc::new(MeshTexture::new(&image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 255, 0, alpha]))));
            Arc::new(Material { colour: Some(colour), surface: None, glow: None, shading: Default::default(), hidden: false })
        };
        let decal = |material: Arc<Material>, multiply: bool, mirrored: bool, along: f32, deep: f32| {
            move |cam: &Camera| {
                let mut to_world: Mat4 = [[0.0; 4]; 4];
                let x = if mirrored { cam.right.map(|v| -v) } else { cam.right };
                to_world[0] = [x[0], x[1], x[2], 0.0];
                to_world[1] = [cam.up[0], cam.up[1], cam.up[2], 0.0];
                to_world[2] = [cam.fwd[0] * deep, cam.fwd[1] * deep, cam.fwd[2] * deep, 0.0];
                to_world[3] = [cam.fwd[0] * along, cam.fwd[1] * along, cam.fwd[2] * along, 1.0];
                let placed = super::super::Decal { material: String::new(), to_world, uv: [0.0, 0.0, 1.0, 1.0], multiply, lit: false };
                vec![gpu::DecalDraw { material: material.clone(), multiply, instances: gpu::decal_instance(&placed).to_vec() }]
            }
        };
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH as f32, HEIGHT as f32));
        let cam = Camera::orbit(&navigate::Pose::default(), true, [0.0; 3], 10.0, rect);
        let pixel = |a: f32, b: f32| {
            let (at, _) = cam.project([0, 1, 2].map(|k| cam.right[k] * a + cam.up[k] * b)).expect("in front of the camera");
            (at.x as u32, at.y as u32)
        };
        let ((mx, my), (ox, oy)) = (pixel(0.0, 0.0), pixel(1.6, 0.0));
        let shots = [
            ("decal", decal(green(255), false, false, 0.0, 1.0)),
            ("decal_half", decal(green(128), false, false, 0.0, 1.0)),
            ("decal_multiply", decal(green(255), true, false, 0.0, 1.0)),
            ("decal_mirrored", decal(green(255), false, true, 0.0, 1.0)),
            // Deep enough to take in the camera ten units off, which sees only the box's far faces.
            ("decal_around_camera", decal(green(255), false, false, 0.0, 40.0)),
            ("decal_missing", decal(green(255), false, false, 3.0, 1.0)),
        ];
        let shot_plain = shoot(&state, false, |_| None, "decal_none").at(mx, my);
        let mut middles = Vec::new();
        for (name, decals) in &shots {
            let shot = shoot_with(&state, false, |_| None, None, None, &|_| Vec::new(), decals, None, name);
            let outside = shot.at(ox, oy);
            assert!(outside[0] > 150 && outside[0] > outside[1] + 60, "{name}: beside the box the square is {:?}", outside);
            middles.push(shot.at(mx, my));
        }
        let [laid, half, multiplied, mirrored, around, missing] = middles[..] else { unreachable!() };
        assert!(laid[1] > 200 && laid[0] < 40, "the decal's middle is {:?}", laid);
        assert!(half[1] > 80 && half[0] > 60, "a half-clear decal's middle is {:?}", half);
        // The lit square is not pure red, so multiplying by green keeps its green and drops its red and blue.
        assert!(multiplied[0] < 30 && multiplied[2] < 30 && multiplied[1].abs_diff(shot_plain[1]) < 12, "{:?} times green is {:?}", shot_plain, multiplied);
        assert_eq!(mirrored, laid, "a mirrored box lays the same");
        assert_eq!(around, laid, "a box around the camera lays the same");
        assert_eq!(missing, shot_plain, "a box beside the square lays {:?}", missing);
    }

    /// An area's diffuse cube lights the square by the face its normal looks toward, where the cube's up is the room's -z,
    /// and the area's exposure brightens the picture.
    #[test]
    #[ignore = "needs a graphics card"]
    fn an_area_lights_by_its_cube_and_exposure() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH as f32, HEIGHT as f32));
        let cam = Camera::orbit(&navigate::Pose::default(), true, [0.0; 3], 10.0, rect);
        // The square faces the camera; the cube face that direction falls on, as `cube_dir` lays a room out.
        let n = cam.fwd.map(|v| -v);
        let d = [n[0], -n[2], n[1]];
        let axis = (0..3).max_by(|&a, &b| d[a].abs().total_cmp(&d[b].abs())).unwrap();
        let facing = axis * 2 + (d[axis] < 0.0) as usize;
        let cube = |lit_face: usize| {
            let mut level = Vec::new();
            for face in 0..6 {
                let colour = if face == lit_face { [0.0, 3.0, 0.0, 1.0] } else { [3.0, 0.0, 0.0, 1.0] };
                for _ in 0..16 * 16 {
                    level.extend(colour.map(|v: f32| half::f16::from_f32(v).to_bits()));
                }
            }
            Cube { size: 16, levels: vec![level].into() }
        };
        let lighting = |lit_face: usize, exposure: f32| {
            let env = crate::parsers::env::Environment { light: [0.0; 3], env_brightness: 1.0, exposure, ..Default::default() };
            Some(Arc::new(Lighting { lamps: Default::default(), noise: None, weather: None, backdrop: None, path: String::new(), env, diffuse: Some(cube(lit_face)), specular: Some(cube(lit_face)) }))
        };
        let white = || {
            let colour = Arc::new(MeshTexture::new(&image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 255, 255, 255]))));
            Some(Arc::new(Material { colour: Some(colour), surface: None, glow: None, shading: Default::default(), hidden: false }))
        };
        let (mx, my) = (WIDTH / 2, HEIGHT / 2);
        let shot = |face: usize, exposure: f32, name: &str| shoot_with(&state, false, |_| None, white(), None, &|_| Vec::new(), &|_| Vec::new(), lighting(face, exposure), name).at(mx, my);
        let facing_lit = shot(facing, 1.0, "cube_facing");
        let mut graded = lighting(facing,1.).unwrap();
        Arc::make_mut(&mut graded).env.table = Some(Arc::new(crate::parsers::env::ColourTable {side:2,texels:[0,0,255,255].repeat(8)}));
        let blue = shoot_with(&state,false, |_| None,white(),None,&|_| Vec::new(),&|_| Vec::new(),Some(graded),"cube_graded").at(mx,my);
        assert!(blue[2] > 180 && blue[1] < 10, "blue LUT: {blue:?}");
        let other_lit = shot((facing + 2) % 6, 1.0, "cube_other");
        assert!(facing_lit[1] as i32 > facing_lit[0] as i32 + 60, "lit by the face it looks at, the square is {:?}", facing_lit);
        assert!(other_lit[0] as i32 > other_lit[1] as i32 + 60, "with another face green, the square is {:?}", other_lit);
        let dim = |face: usize, exposure: f32, name: &str| {
            let env = crate::parsers::env::Environment { light: [0.0; 3], env_brightness: 0.05, exposure, ..Default::default() };
            let lighting = Some(Arc::new(Lighting { lamps: Default::default(), noise: None, weather: None, backdrop: None, path: String::new(), env, diffuse: Some(cube(face)), specular: Some(cube(face)) }));
            shoot_with(&state, false, |_| None, white(), None, &|_| Vec::new(), &|_| Vec::new(), lighting, name).at(mx, my)
        };
        let (plain, exposed) = (dim(facing, 1.0, "cube_dim"), dim(facing, 3.0, "cube_exposed"));
        assert!(exposed[1] as i32 > plain[1] as i32 + 20, "an exposure of 3 shows {:?} where 1 shows {:?}", exposed, plain);
        // Below 1, as in the game, exposure leaves the picture as it is.
        assert_eq!(dim(facing, 0.5, "cube_underexposed"), plain);
    }

    /// With the area's cubes, the sky shows them behind the model, and the reference balls stand in the bottom left corner:
    /// the mirror ball shows the cube, the matte one the light on grey. Without them, the backdrop and the corner stay as they were.
    #[test]
    #[ignore = "needs a graphics card"]
    fn the_sky_and_the_reference_balls_draw_when_asked() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let (width, height) = (256u32, 192u32);
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height as f32));
        let cam = Camera::orbit(&navigate::Pose::default(), true, [0.0; 3], 10.0, rect);
        let corner = |a: f32, b: f32| [0, 1, 2].map(|k| cam.right[k] * a + cam.up[k] * b);
        let mut mesh = empty();
        mesh.positions = vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
        mesh.normals = vec![cam.fwd.map(|v| -v); 4];
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        let mesh = mesh.finish();
        let green = {
            let mut level = Vec::new();
            for _ in 0..6 * 16 * 16 {
                level.extend([0.0f32, 2.0, 0.0, 1.0].map(|v| half::f16::from_f32(v).to_bits()));
            }
            Cube { size: 16, levels: vec![level].into() }
        };
        let env = crate::parsers::env::Environment { light: [0.0; 3], env_brightness: 1.0, ..Default::default() };
        let lighting = Arc::new(Lighting { lamps: Default::default(), noise: None, weather: None, backdrop: None, path: String::new(), env, diffuse: Some(green.clone()), specular: Some(green) });
        let shot = |surround: gpu::Surround, name: &str| {
            let view = gpu::View {
                mesh: &mesh,
                positions: &mesh.positions,
                normals: &mesh.normals,
                tangents: &mesh.tangents,
                pose: 1,
                draws: vec![Draw { first: 0, count: 6, material: None, tint: [0.9, 0.1, 0.1], darkest: 0.3, hidden: false }],
                cam: &cam,
                rect,
                lit: true,
                cull: false,
                wireframe: false,
                dark: true,
                key: cam.fwd.map(|v| -v),
                fill: cam.right,
                up: [0.0, 0.0, -1.0],
                flat_light: cam.fwd.map(|v| -v),
                centre: [0.0; 3],
                target: [0.0; 3],
                radius: 3.0,
                reach: 3.0,
                z_up: true,
                floor: f32::NAN,
                step: 1.0,
                line: egui::Color32::GRAY,
                effects: None,
                skinning: None,
                extras: Vec::new(),
                decals: Vec::new(),
                lighting: Some(lighting.clone()),
            };
            let mut scene = gpu::scene(view, |_| None);
            scene.surround(surround, rect.size());
            let pixels = capture(&state, &scene, [width, height], name);
            move |x: u32, y: u32| {
                let i = ((y * width + x) * 4) as usize;
                [pixels[i], pixels[i + 1], pixels[i + 2]]
            }
        };
        let plain = shot(gpu::Surround::default(), "surround_plain");
        let shown = shot(gpu::Surround { sky: true, probes: true, ..Default::default() }, "surround_shown");
        let greenish = |c: [u8; 3]| c[1] as i32 > c[0] as i32 + 60 && c[1] as i32 > c[2] as i32 + 60;
        // The top right corner: the backdrop's grey without the sky, the green cube with it.
        assert!(!greenish(plain(width - 3, 3)), "without the sky the corner is {:?}", plain(width - 3, 3));
        assert!(greenish(shown(width - 3, 3)), "with the sky the corner is {:?}", shown(width - 3, 3));
        let r = gpu::PROBE_RADIUS;
        let (mirror, matte) = ((gpu::PROBE_MARGIN + r) as u32, (gpu::PROBE_MARGIN + r + 2.4 * r) as u32);
        let y = height - (gpu::PROBE_MARGIN + r) as u32;
        // The mirror ball reflects the green cube; the matte ball is grey lit by green, so green too, and darker.
        assert!(greenish(shown(mirror, y)), "the mirror ball's middle is {:?}", shown(mirror, y));
        assert!(shown(matte, y)[1] > shown(matte, y)[0] && shown(matte, y)[1] < shown(mirror, y)[1], "the matte ball's middle is {:?}", shown(matte, y));
        let (spot, edge) = (plain(mirror, y), plain(width - 3, y));
        assert!(spot.iter().zip(edge).all(|(a, b)| a.abs_diff(b) <= 2), "without the balls their corner is {:?}, the backdrop {:?}", spot, edge);
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn the_player_light_lights_what_is_near_it() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let (width, height) = (256u32, 192u32);
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height as f32));
        let cam = Camera::orbit(&navigate::Pose::default(), true, [0.0; 3], 10.0, rect);
        let corner = |a: f32, b: f32| [0, 1, 2].map(|k| cam.right[k] * a + cam.up[k] * b);
        let mut mesh = empty();
        mesh.positions = vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
        mesh.normals = vec![cam.fwd.map(|v| -v); 4];
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        let mesh = mesh.finish();
        let green = {
            let mut level = Vec::new();
            for _ in 0..6 * 16 * 16 {
                level.extend([0.0f32, 2.0, 0.0, 1.0].map(|v| half::f16::from_f32(v).to_bits()));
            }
            Cube { size: 16, levels: vec![level].into() }
        };
        let env = crate::parsers::env::Environment { light: [0.0; 3], env_brightness: 0.2, player_light: [0.0, 0.0, 3.0], ..Default::default() };
        let lighting = Arc::new(Lighting { lamps: Default::default(), noise: None, weather: None, backdrop: None, path: String::new(), env, diffuse: Some(green.clone()), specular: Some(green) });
        let shot = |surround: gpu::Surround, name: &str| {
            let view = gpu::View {
                mesh: &mesh,
                positions: &mesh.positions,
                normals: &mesh.normals,
                tangents: &mesh.tangents,
                pose: 1,
                draws: vec![Draw { first: 0, count: 6, material: None, tint: [0.9, 0.1, 0.1], darkest: 0.3, hidden: false }],
                cam: &cam,
                rect,
                lit: true,
                cull: false,
                wireframe: false,
                dark: true,
                key: cam.fwd.map(|v| -v),
                fill: cam.right,
                up: [0.0, 0.0, -1.0],
                flat_light: cam.fwd.map(|v| -v),
                centre: [0.0; 3],
                target: [0.0; 3],
                radius: 3.0,
                reach: 3.0,
                z_up: true,
                floor: f32::NAN,
                step: 1.0,
                line: egui::Color32::GRAY,
                effects: None,
                skinning: None,
                extras: Vec::new(),
                decals: Vec::new(),
                lighting: Some(lighting.clone()),
            };
            let mut scene = gpu::scene(view, |_| None);
            scene.surround(surround, rect.size());
            let pixels = capture(&state, &scene, [width, height], name);
            move |x: u32, y: u32| {
                let i = ((y * width + x) * 4) as usize;
                [pixels[i], pixels[i + 1], pixels[i + 2]]
            }
        };
        // The light stands between the square and the camera, reaching past the square but not to the camera.
        let near = gpu::PlayerLight { at: cam.fwd.map(|v| v * -3.0), reach: 6.0, centre: [0.0; 3] };
        let dark = shot(gpu::Surround { probes: true, ..Default::default() }, "player_off");
        let lit = shot(gpu::Surround { probes: true, player: Some(near), ..Default::default() }, "player_on");
        let far = shot(gpu::Surround { probes: true, player: Some(gpu::PlayerLight { at: [40.0, 0.0, 0.0], ..near }), ..Default::default() }, "player_far");
        let (x, y) = (width / 2, height / 2);
        assert!(lit(x, y)[2] > dark(x, y)[2] + 40, "the square's middle is {:?} lit by the player, {:?} without", lit(x, y), dark(x, y));
        assert!(far(x, y)[2].abs_diff(dark(x, y)[2]) <= 2, "a player light out of reach still shows: {:?} against {:?}", far(x, y), dark(x, y));
        let r = gpu::PROBE_RADIUS;
        let (matte, ball_y) = ((gpu::PROBE_MARGIN + r + 2.4 * r) as u32, height - (gpu::PROBE_MARGIN + r) as u32);
        assert!(lit(matte, ball_y)[2] > dark(matte, ball_y)[2] + 20, "the matte ball is {:?} with the player light, {:?} without", lit(matte, ball_y), dark(matte, ball_y));
    }

    /// A real hideout drawn whole from above as the hideout view draws it, with its doodads, decals and textures, lit by
    /// its `.env` and again by the preview's own lights, for the eye: `%TEMP%\ggpk_wgpu_hideout_*.png`.
    /// `HIDEOUT` picks another `.hideout`.
    #[test]
    #[ignore = "needs a graphics card and the game files"]
    fn a_real_hideout_draws() {
        let path = std::env::var("HIDEOUT").unwrap_or_else(|_| "metadata/terrain/hideouts/beaconofsalvation/decoration.hideout".to_string());
        draw_real("hideout", Some(&|files| crate::ui::hideout_viewer::Hideout::load(&path, files)));
    }

    /// A real level, laid out room by room from its graph, draws the same way, into `%TEMP%\ggpk_wgpu_level_area.png`.
    /// `LEVEL` picks another `.dgr`.
    #[test]
    #[ignore = "needs a graphics card and the game files"]
    fn a_real_level_draws() {
        let path = std::env::var("LEVEL").unwrap_or_else(|_| "metadata/terrain/gallows/act1/1_11/graphs/huntinggroundse_n.dgr".to_string());
        draw_real("level", Some(&|files| {
            let started = std::time::Instant::now();
            let level = crate::ui::hideout_viewer::Hideout::level(&path, files);
            let copies: usize = level.ground_sets.iter().map(|s| s.placed.len()).sum();
            println!("built in {:.1}s: {} rooms in {} places, {} cell meshes in {copies} copies, {} doodads, {} decals", started.elapsed().as_secs_f32(), level.rooms.len(), level.rooms.iter().map(|r| r.1).sum::<usize>(), level.ground_sets.len(), level.doodads.iter().map(|d| d.placed.len()).sum::<usize>(), level.decals.len());
            level
        }));
    }

    #[test]
    #[ignore = "needs GPU, an installed game and the DAT schema"]
    fn a_world_hideout_draws_with_wgpu() {
        draw_real("world", None);
    }

    /// Builds a real hideout or level with `build` and draws it lit by its area and by the studio, into `%TEMP%\ggpk_wgpu_{name}_*.png`.
    fn draw_real(name: &str, build: Option<&dyn Fn(&crate::ui::hideout_viewer::Files) -> crate::ui::hideout_viewer::Hideout>) {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let (reader, steam, index) = crate::parsers::real_install();
        let one = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let many = |paths: &[String]| crate::bundles::extract::extract_many(paths, &index, reader.as_ref(), steam.as_ref());
        let schema: Option<crate::dat::schema::Schema> = std::fs::read_to_string(crate::settings::AppSettings::get_app_data_dir().join("schema.min.json")).ok().and_then(|t| serde_json::from_str(&t).ok());
        let files = crate::ui::hideout_viewer::Files { one: &one, many: &many, schema: schema.as_ref() };
        let hideout = if let Some(build) = build { build(&files) } else {
            use crate::ui::world::{hideout_viewer as world, hideouts_page};
            let read = crate::bundles::extract::FileByFile::new(&index,reader.as_ref(),steam.as_ref());
            let one = |p:&str| read.read(p);
            let areas = hideouts_page::read_hideouts(&one,&many,schema.as_ref().unwrap(),true).unwrap();
            let area = areas.iter().find(|a| a.rooms == 1 && a.drawable()).unwrap();
            let files = world::Files {one:&one,many:&many,progress:None};
            let mut built = world::Hideout::area(&area.name,&area.graph,&area.env,area.seeded(),&[],&files);
            let mut scene = crate::ui::hideout_viewer::Hideout::empty();
            let preview = crate::ui::world::WgpuWorld::take(&mut built,&one).unwrap();
            scene.name = built.name;
            scene.ground = Some(preview.mesh);
            scene.lighting = preview.lighting;
            assert!(scene.lighting.is_some());
            scene
        };
        println!("{}: {}", hideout.name, hideout.left_out.join(" "));
        let ground = hideout.ground.as_ref().expect("the hideout has ground");
        let mut wanted: Vec<String> = ground.materials.iter().flatten().cloned().collect();
        wanted.extend(hideout.ground_sets.iter().chain(&hideout.doodads).flat_map(|d| d.mesh.materials.iter().flatten().cloned()));
        wanted.extend(hideout.decals.iter().map(|d| d.material.clone()));
        wanted.sort();
        wanted.dedup();
        let materials: super::super::Materials = crate::ui::content_view::fetch_mesh_textures(reader.as_ref(), &index, steam.as_ref(), &Default::default(), wanted).into_iter().map(|(p, m)| (p, m.map(Arc::new))).collect();
        println!("{} materials, {} read", materials.len(), materials.values().filter(|m| m.is_some()).count());

        let (low, high) = (ground.min, ground.max);
        // AT gives the point looked at as fractions of the box across and along, "0.5,0.5" its middle.
        let at: Vec<f32> = std::env::var("AT").ok().map(|a| a.split(',').filter_map(|v| v.parse().ok()).collect()).unwrap_or_default();
        let centre = [0, 1, 2].map(|k| low[k] + (high[k] - low[k]) * at.get(k).copied().unwrap_or(0.5));
        let radius = (0..3).map(|k| (high[k] - low[k]).powi(2)).sum::<f32>().sqrt() * 0.5;
        let size = [1280u32, 720];
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32));
        let angle = |name: &str, or: f32| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
        let pose = navigate::Pose { yaw: angle("YAW", 0.785), pitch: angle("PITCH", 0.95), zoom: 1.0, focus: centre };
        let zoom: f32 = std::env::var("ZOOM").ok().and_then(|z| z.parse().ok()).unwrap_or(1.0);
        let cam = Camera::orbit(&pose, true, centre, radius * 1.9 / zoom, rect);
        let mut asked = Vec::new();
        let draws: Vec<Draw> = ground
            .shapes
            .iter()
            .enumerate()
            .map(|(i, (_, start, count))| {
                let material = ground.materials.get(i).cloned().flatten().and_then(|m| materials.get(&m).cloned().flatten());
                let (tint, darkest) = super::super::surface_tint(material.as_ref().is_some_and(|m| m.colour.is_some()), true, super::super::shape_color(i, true));
                Draw { first: start * 3, count: count * 3, hidden: material.as_ref().is_some_and(|m| m.hidden), material, tint, darkest }
            })
            .collect();
        // OCCLUSION gives another power for the ambient occlusion (0 leaves it out), to tell what it does.
        let area = hideout.lighting.clone().map(|l| match std::env::var("OCCLUSION").ok().and_then(|p| p.parse::<f32>().ok()) {
            Some(power) => {
                let mut changed = (*l).clone();
                changed.env.occlusion_power = power;
                Arc::new(changed)
            }
            None => l,
        });
        for (name, lighting) in [(format!("{name}_area"), area), (format!("{name}_studio"), None)] {
            let key = lighting.as_ref().map_or_else(|| super::super::norm([0.3, 0.4, -0.85]), |l| l.env.toward_light());
            let view = gpu::View {
                mesh: ground,
                positions: &ground.positions,
                normals: &ground.normals,
                tangents: &ground.tangents,
                pose: 1,
                draws: draws.clone(),
                cam: &cam,
                rect,
                lit: true,
                cull: false,
                wireframe: false,
                dark: true,
                key,
                fill: cam.right,
                up: [0.0, 0.0, -1.0],
                flat_light: key,
                centre,
                target: centre,
                radius,
                reach: radius * 1.1,
                z_up: true,
                floor: f32::NAN,
                step: 1.0,
                line: egui::Color32::GRAY,
                effects: None,
                skinning: None,
                extras: hideout
                    .ground_sets
                    .iter()
                    .chain(&hideout.doodads)
                    .map(|d| gpu::Extra { mesh: &d.mesh, draws: super::super::extra_draws(&d.mesh, true, true, true, &materials, &mut asked), placed: &d.placed })
                    .collect(),
                decals: super::super::decal_draws(&hideout.decals, true, &materials, &mut asked),
                lighting,
            };
            let mut scene = gpu::scene(view, |_| None);
            // SURROUND=1 shows the area's sky and the reference balls as the preview's Sky and Balls do, and the area's
            // player light over the middle of the room.
            if std::env::var("SURROUND").is_ok_and(|v| v == "1") {
                let player = gpu::PlayerLight { at: [centre[0], centre[1], centre[2] - radius * 0.1], reach: radius * 0.35, centre };
                scene.surround(gpu::Surround { sky: true, probes: true, bloom: true, player: Some(player).filter(|_| std::env::var("PLAYER").map_or(true, |v| v != "0")) }, rect.size());
                eprintln!("player light {:?} at {:?}", scene.player_light, scene.player);
            }
            let pixels = capture(&state, &scene, size, &name);
            let lit = pixels.chunks_exact(4).filter(|p| p[0] as u32 + p[1] as u32 + p[2] as u32 > 30).count();
            assert!(lit * 4 > pixels.len() / 4, "{name}: only {lit} pixels show anything");
        }
    }

    /// Each class looks out of eyes with an iris and a dark pupil: the eyeballs, drawn from in front, show both the white
    /// and the pupil. Into `%TEMP%\\ggpk_wgpu_eyes_*.png`; `YAW` turns the camera.
    #[test]
    #[ignore = "needs a graphics card and the game files"]
    fn every_class_has_an_iris_in_its_eyes() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let (reader, steam, index) = crate::parsers::real_install();
        let mut loader = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let yaw = std::env::var("YAW").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
        let size = [640u32, 480];
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32));
        let mut problems = Vec::new();
        for class in ["Dex", "Int", "Str", "DexInt", "StrDex", "StrInt"].iter().flat_map(|c| ["", "b"].map(|b| format!("Metadata/Characters/{c}/{c}Four{b}.ao"))) {
            let name = class.rsplit('/').next().unwrap().trim_end_matches(".ao").to_ascii_lowercase();
            let Some(mesh) = crate::ui::animated_object_viewer::AnimatedObject::load_carrying(&class, None, &mut loader).and_then(|o| o.mesh) else {
                println!("{name}: no model");
                continue;
            };
            let eyes: Vec<usize> = (0..mesh.shapes.len()).filter(|&i| mesh.materials.get(i).cloned().flatten().is_some_and(|m| m.to_ascii_lowercase().contains("body_") && m.to_ascii_lowercase().ends_with("eyesc.mat"))).collect();
            let corners: Vec<[f32; 3]> = eyes.iter().flat_map(|&i| mesh.indices[mesh.shapes[i].1 * 3..(mesh.shapes[i].1 + mesh.shapes[i].2) * 3].iter().map(|&v| mesh.positions[v as usize])).collect();
            if corners.is_empty() {
                println!("{name}: no eyes among {:?}", mesh.materials.iter().flatten().collect::<Vec<_>>());
                continue;
            }
            let (low, high) = corners.iter().fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), p| ([0, 1, 2].map(|k| lo[k].min(p[k])), [0, 1, 2].map(|k| hi[k].max(p[k]))));
            let centre = [0, 1, 2].map(|k| (low[k] + high[k]) * 0.5);
            let mut wanted: Vec<String> = mesh.materials.iter().flatten().cloned().collect();
            wanted.sort();
            wanted.dedup();
            let materials: super::super::Materials = crate::ui::content_view::fetch_mesh_textures(reader.as_ref(), &index, steam.as_ref(), &Default::default(), wanted).into_iter().map(|(p, m)| (p, m.map(Arc::new))).collect();
            let cam = Camera::orbit(&navigate::Pose { yaw, pitch: 0.0, zoom: 1.0, focus: centre }, true, centre, 28.0, rect);
            let draw = |only_eyes: bool, name: &str| {
                let shapes = mesh.shapes.iter().enumerate().filter(|(i, _)| !only_eyes || eyes.contains(i));
                let draws = shapes.map(|(i, (_, start, count))| {
                    let material = mesh.materials.get(i).cloned().flatten().and_then(|m| materials.get(&m).cloned().flatten());
                    let (tint, darkest) = super::super::surface_tint(material.as_ref().is_some_and(|m| m.colour.is_some()), true, super::super::shape_color(i, true));
                    Draw { first: start * 3, count: count * 3, hidden: material.as_ref().is_some_and(|m| m.hidden), material, tint, darkest }
                });
                let key = super::super::norm([0, 1, 2].map(|k| cam.eye[k] - centre[k] + if k == 2 { -8.0 } else { 0.0 }));
                let view = gpu::View {
                    mesh: &mesh, positions: &mesh.positions, normals: &mesh.normals, tangents: &mesh.tangents, pose: 1, draws: draws.collect(), cam: &cam, rect,
                    lit: true, cull: false, wireframe: false, dark: true, key, fill: cam.right, up: [0.0, 0.0, -1.0], flat_light: key,
                    centre, target: centre, radius: 40.0, reach: 44.0, z_up: true, floor: f32::NAN, step: 1.0, line: egui::Color32::GRAY,
                    effects: None, skinning: None, extras: Vec::new(), decals: Vec::new(), lighting: None,
                };
                capture(&state, &gpu::scene(view, |_| None), size, name)
            };
            draw(false, &format!("eyes_{name}"));
            let bare = draw(true, &format!("eyes_{name}_bare"));
            // The eyeball left of the middle: its outline, then what is dark in the inner half of it.
            let sum = |x: usize, y: usize| bare[(y * size[0] as usize + x) * 4..][..3].iter().map(|&c| c as u32).sum::<u32>();
            let white: Vec<(usize, usize)> = (0..size[1] as usize).flat_map(|y| (0..size[0] as usize / 2).map(move |x| (x, y))).filter(|&(x, y)| sum(x, y) > 330).collect();
            let span = |of: &dyn Fn(&(usize, usize)) -> usize| (white.iter().map(of).min().unwrap_or(0), white.iter().map(of).max().unwrap_or(0));
            let ((left, right), (top, bottom)) = (span(&|p| p.0), span(&|p| p.1));
            let inner = |(from, to): (usize, usize)| from + (to - from) / 4..to - (to - from) / 4;
            let dark = inner((top, bottom)).flat_map(|y| inner((left, right)).map(move |x| (x, y))).filter(|&(x, y)| sum(x, y) < 150).count();
            println!("{name}: {} eye shapes, {} white pixels, {dark} dark within", eyes.len(), white.len());
            if white.len() < 200 || dark < 40 {
                problems.push(name);
            }
        }
        assert!(problems.is_empty(), "no white or no pupil in the eyes of {problems:?}");
    }

    /// The card skins the square as the processor does: bound to a bone that turns it a quarter about the view axis,
    /// moves it aside and lifts it, it lands on the same pixels whichever moves it, and away from where it was.
    #[test]
    #[ignore = "needs a graphics card"]
    fn each_copy_of_a_model_stands_where_its_matrix_puts_it() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH as f32, HEIGHT as f32));
        let cam = Camera::orbit(&navigate::Pose::default(), true, [0.0; 3], 10.0, rect);
        // In front of the red square: one copy as it is, one at half the size, each a unit to a side.
        let spot = |cam: &Camera, side: f32| [0, 1, 2].map(|k| cam.right[k] * side - cam.fwd[k]);
        let copies = |cam: &Camera| {
            let place = |scale: f32, at: [f32; 3]| -> Mat4 { [[scale, 0.0, 0.0, 0.0], [0.0, scale, 0.0, 0.0], [0.0, 0.0, scale, 0.0], [at[0], at[1], at[2], 1.0]] };
            vec![place(1.0, spot(cam, -1.0)), place(0.5, spot(cam, 1.0))]
        };
        let shot = shoot_with(&state, false, |_| None, None, None, &copies, &|_| Vec::new(), None, "copies");
        let at = |p: [f32; 3]| {
            let (screen, _) = cam.project(p).expect("in front of the camera");
            shot.at(screen.x as u32, screen.y as u32)
        };
        for side in [-1.0, 1.0] {
            let p = at(spot(&cam, side));
            assert!(p[1] > p[0] + 80, "the copy at {side} is {:?}, not green", p);
        }
        let between = at([0.0; 3]);
        assert!(between[0] > between[1] + 80, "between the copies the red square shows, not {:?}", between);
        // The half-size copy reaches half a unit's width less far: past it, the red square again.
        let past = at(spot(&cam, 1.4));
        assert!(past[0] > past[1] + 80, "past the small copy is {:?}", past);
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn the_card_skins_as_the_processor_does() {
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        if !Preview::new(&state, Status::default()).pipelines.as_ref().is_ok_and(|p| p.skinned.is_some()) {
            eprintln!("this device cannot skin on the card; skipped");
            return;
        }
        // Rows act on a point as a row vector: the turn about the view axis, then the shift.
        let bones = |cam: &Camera| {
            let (r, u, f) = (cam.right, cam.up, cam.fwd);
            let to = |v: [f32; 3]| [v[0], v[1], v[2], 0.0];
            let cols = [0, 1, 2].map(|k| [0, 1, 2].map(|j| r[k] * u[j] - u[k] * r[j] + f[k] * f[j]));
            let mut turn: crate::parsers::model::pose::Mat4 = [to(cols[0]), to(cols[1]), to(cols[2]), [0.0, 0.0, 0.0, 1.0]];
            for k in 0..3 {
                turn[3][k] = r[k] * 3.0 + u[k] * 1.0;
            }
            vec![crate::parsers::model::pose::IDENTITY, turn]
        };
        let still = shoot(&state, false, |_| None, "unskinned");
        let card = shoot_with(&state, false, |_| None, None, Some((&bones, true)), &|_| Vec::new(), &|_| Vec::new(), None, "skinned_card");
        let processor = shoot_with(&state, false, |_| None, None, Some((&bones, false)), &|_| Vec::new(), &|_| Vec::new(), None, "skinned_processor");
        let differ = |a: &Shot, b: &Shot| a.0.chunks(4).zip(b.0.chunks(4)).filter(|(x, y)| x.iter().zip(y.iter()).any(|(p, q)| p.abs_diff(*q) > 3)).count();
        let total = (WIDTH * HEIGHT) as usize;
        assert!(differ(&card, &processor) < total / 200, "{} pixels differ between the card's and the processor's skinning", differ(&card, &processor));
        assert!(differ(&card, &still) > total / 20, "the skinned square did not move");
    }


    /// How long one picture of a real object's effects takes, stage by stage, on the processor and on the card.
    ///
    /// `cargo test --release effects_gpu_bench -- --ignored --nocapture`; `BENCH_OBJECTS` takes `;`-separated `.ao` paths, each
    /// with `@clip` to play that clip, and `BENCH_SCAN=n` lists the busiest of every n-th monster instead.
    #[test]
    #[ignore = "needs a graphics card and the game"]
    fn effects_gpu_bench() {
        use crate::ui::effects::{sim, Shown, When};
        use crate::ui::mesh_preview::MeshPreview;
        let Some(state) = render_state_with(|a| Profiler::features(a).unwrap_or_default()) else {
            eprintln!("no graphics card");
            return;
        };
        let info = state.adapter.get_info();
        println!("card: {} ({:?}), timestamps: {}", info.name, info.backend, Profiler::features(&state.adapter).is_some());
        let (reader, steam, index) = crate::parsers::real_install();
        let fetch = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let mut loader = |p: &str| fetch(p);
        if std::env::var("BENCH_SCAN").is_ok() {
            // The monsters whose busiest clip keeps the most particles alive, to measure on.
            let mut all: Vec<String> = index.files.values().map(|f| f.path.clone()).filter(|p| p.starts_with("metadata/monsters/") && p.ends_with(".ao")).collect();
            all.sort();
            let step = std::env::var("BENCH_SCAN").ok().and_then(|v| v.parse().ok()).unwrap_or(20);
            let mut peaks: Vec<(usize, String, String)> = Vec::new();
            for path in all.iter().step_by(step) {
                let Some(object) = crate::ui::animated_object_viewer::AnimatedObject::load_carrying(path, None, &mut loader) else { continue };
                let (Some(effects), Some(skeleton)) = (&object.effects, &object.skeleton) else { continue };
                let mut clips: Vec<String> = effects.notes.iter().filter_map(|n| if let When::During { clip, .. } = &n.when { Some(clip.clone()) } else { None }).collect();
                clips.sort();
                clips.dedup();
                let mut best = (0, String::new());
                for name in clips.iter().map(Some).chain([None]) {
                    let clip = match name {
                        Some(n) => skeleton.clips.iter().position(|c| c.name.eq_ignore_ascii_case(n)),
                        None => (!skeleton.clips.is_empty()).then_some(0),
                    };
                    let length = clip.map_or(1.0, |c| skeleton.clips[c].seconds());
                    let mut poses = sim::Poses::default();
                    for k in 0..40 {
                        let clock = sim::Clock { clip, length, looping: true, now: k as f64 * length.max(0.5) as f64 / 20.0 };
                        let n = sim::frame(effects, skeleton, &clock, &mut poses).particles;
                        if n > best.0 {
                            best = (n, clip.map_or("-".to_string(), |c| skeleton.clips[c].name.clone()));
                        }
                    }
                }
                peaks.push((best.0, path.clone(), best.1));
            }
            peaks.sort_by(|a, b| b.0.cmp(&a.0));
            println!("{} objects with effects scanned", peaks.len());
            for (n, path, clip) in peaks.iter().take(15) {
                println!("  {n:>7} particles  {path}  {clip}");
            }
            return;
        }
        let objects: Vec<String> = std::env::var("BENCH_OBJECTS")
            .map(|v| v.split(';').map(str::to_string).collect())
            // The busiest the scan found: thousands of particles, then hundreds.
            .unwrap_or_else(|_| {
                ["metadata/monsters/dredgefiend/dredgefiend.ao@death_bwd_01", "metadata/monsters/crazedcannibalpicts/crazedcannibalpicts_female/staff/conquerors/crazedcannibalpicts_female_1.ao@teleport_01", "metadata/monsters/atziri/phase1/atziriphase1clone.ao@fire_spear_01", "metadata/monsters/chaosgodowlboss/chaosgodowlbossminion.ao@tornado_start_01"]
                    .map(str::to_string)
                    .to_vec()
            });
        let (width, height) = (1280_u32, 720_u32);
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height as f32));
        const WARM: usize = 30;
        const FRAMES: usize = 120;
        for asked in &objects {
            let (path, wanted_clip) = match asked.split_once('@') {
                Some((p, c)) => (p, Some(c)),
                None => (asked.as_str(), None),
            };
            let Some(object) = crate::ui::animated_object_viewer::AnimatedObject::load_carrying(path, None, &mut loader) else {
                println!("{path}: could not be loaded");
                continue;
            };
            let (Some(effects), Some(skeleton), Some(mesh)) = (&object.effects, &object.skeleton, &object.mesh) else {
                println!("{path}: no effects, skeleton or mesh");
                continue;
            };
            // The clip most effects play in, else the first.
            let mut counts: HashMap<&str, usize> = HashMap::new();
            for note in &effects.notes {
                if let When::During { clip, .. } = &note.when {
                    *counts.entry(clip.as_str()).or_default() += 1;
                }
            }
            let busiest = wanted_clip.map(str::to_string).or_else(|| counts.into_iter().max_by_key(|(_, n)| *n).map(|(c, _)| c.to_string()));
            let clip = busiest.and_then(|b| skeleton.clips.iter().position(|c| c.name.eq_ignore_ascii_case(&b))).or((!skeleton.clips.is_empty()).then_some(0));
            let length = clip.map_or(1.0, |c| skeleton.clips[c].seconds());
            let (low, high) = skeleton.bind.iter().fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), m| (std::array::from_fn(|k| lo[k].min(m[3][k])), std::array::from_fn(|k| hi[k].max(m[3][k]))));
            let centre: [f32; 3] = std::array::from_fn(|k| (low[k] + high[k]) * 0.5);
            let radius = (0..3).map(|k| (high[k] - low[k]).powi(2)).sum::<f32>().sqrt().max(100.0) * 0.5;
            let cam = Camera::orbit(&navigate::Pose::default(), true, centre, radius * 3.0, rect);
            let draws = vec![Draw { first: 0, count: mesh.indices.len(), material: None, tint: [0.6, 0.6, 0.6], darkest: 0.3, hidden: false }];
            let clip_name = clip.map_or("-", |c| skeleton.clips[c].name.as_str());
            println!("\n{path}: clip {clip_name} ({length:.2} s), {} emitters, {} trails, {} triangles of model, {width}x{height}", effects.emitters.len(), effects.trails.len(), mesh.indices.len() / 3);
            // The textures the effects sample, as the window would load them; `BENCH_TEXTURES=0` draws them white.
            let materials: crate::ui::mesh_preview::Materials = if std::env::var("BENCH_TEXTURES").is_ok_and(|v| v == "0") {
                crate::ui::mesh_preview::Materials::new()
            } else {
                let mut wanted = Vec::new();
                let mut poses = sim::Poses::default();
                for step in (0..WARM + FRAMES).step_by(10) {
                    let clock = sim::Clock { clip, length, looping: true, now: step as f64 / 60.0 };
                    let frame = sim::frame(effects, skeleton, &clock, &mut poses);
                    let shown = Shown { frame: &frame, looks: &effects.looks, meshes: &effects.meshes, pool: None };
                    MeshPreview::effect_scene(&shown, &cam, false, &crate::ui::mesh_preview::Materials::new(), &mut wanted);
                }
                let materials: crate::ui::mesh_preview::Materials = crate::ui::content_view::fetch_mesh_textures(reader.as_ref(), &index, steam.as_ref(), &Default::default(), wanted).into_iter().map(|(p, m)| (p, m.map(Arc::new))).collect();
                println!("    {} textures, {} read", materials.len(), materials.values().filter(|m| m.is_some()).count());
                materials
            };
            // How many times over the effects' cards cover the picture, by the look's first texture, from the processor's cards.
            let mut covered: HashMap<String, (f64, usize)> = HashMap::new();
            let modes: Vec<String> = std::env::var("BENCH_MODES").map(|v| v.split(',').map(str::to_string).collect()).unwrap_or_else(|_| ["kept", "flown", "processor"].map(str::to_string).to_vec());
            for mode in modes.iter().map(String::as_str) {
                let flies = mode != "processor";
                let mut pool = (mode == "kept" || mode == "full").then(|| crate::ui::effects::pool::Pool::new(effects));
                let mut preview = Preview::new(&state, Status::default());
                lock(&preview.status).measure = true;
                let mut poses = sim::Poses::default();
                let mut cpu: Vec<(&'static str, Vec<f64>)> = ["simulate", "cards and births", "scene", "encode and upload", "card wall"].iter().map(|n| (*n, Vec::new())).collect();
                let mut gpu_times: Vec<(&'static str, Vec<f64>)> = Vec::new();
                let (mut particles, mut bytes) = (0, 0);
                let mut sizes: Vec<(usize, usize)> = Vec::new();
                let (mut most_model_triangles, mut model_instances) = (0, 0);
                for step in 0..WARM + FRAMES {
                    let clock = sim::Clock { clip, length, looping: true, now: step as f64 / 60.0 };
                    let mut timer = std::time::Instant::now();
                    let mut lap = |at: usize, cpu: &mut Vec<(&'static str, Vec<f64>)>| {
                        if step >= WARM {
                            cpu[at].1.push(timer.elapsed().as_secs_f64() * 1000.0);
                        }
                        timer = std::time::Instant::now();
                    };
                    let kept = pool.as_ref().map_or(Vec::new(), |p| p.kept.clone());
                    let frame = sim::frame_without(effects, skeleton, &clock, &mut poses, &kept);
                    let pooled = pool.as_mut().map(|p| p.update(effects, skeleton, &clock, &mut poses));
                    lap(0, &mut cpu);
                    let kept_count: usize = pooled.iter().flat_map(|p| &p.runs).map(|r| r.count).sum();
                    let shown = Shown { frame: &frame, looks: &effects.looks, meshes: &effects.meshes, pool: pooled.as_ref() };
                    let mut scene_effects = MeshPreview::effect_scene(&shown, &cam, flies, &materials, &mut Vec::new());
                    if mode == "full" {
                        scene_effects.draws.iter_mut().for_each(|d| d.low = false);
                    }
                    lap(1, &mut cpu);
                    if !flies && step >= WARM {
                        let screen = (width * height) as f64;
                        for draw in scene_effects.draws.iter().filter(|d| d.model.is_none() && !d.flown && !d.pooled) {
                            let corners = &scene_effects.vertices[draw.first * VERTEX..(draw.first + draw.count) * VERTEX];
                            let area: f64 = corners
                                .chunks_exact(VERTEX * 3)
                                .filter_map(|t| {
                                    let p: Vec<egui::Pos2> = (0..3).map(|i| cam.project([t[i * VERTEX], t[i * VERTEX + 1], t[i * VERTEX + 2]]).map(|(p, _)| p)).collect::<Option<_>>()?;
                                    let a = ((p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[2].x - p[0].x) * (p[1].y - p[0].y)).abs() as f64 * 0.5;
                                    Some(a.min(screen))
                                })
                                .sum();
                            let texture = draw.look.layers.iter().find_map(|l| l.texture.as_deref()).map_or("(no texture)", |t| t.rsplit('/').next().unwrap_or(t));
                            let label = format!("{texture}{}{}", if draw.look.bend.is_some() { " haze" } else { "" }, match draw.blend { Blend::Additive => " add", Blend::Alpha => " alpha", Blend::Premultiplied => " premul" });
                            let entry = covered.entry(label).or_default();
                            entry.0 += area / screen / FRAMES as f64;
                            entry.1 = entry.1.max(draw.count / 6);
                        }
                    }
                    let model_triangles: usize = scene_effects.draws.iter().filter_map(|d| d.model.map(|m| d.count * scene_effects.models.get(m).map_or(0, |m| m.corners.len() / 3))).sum();
                    if step >= WARM {
                        most_model_triangles = most_model_triangles.max(model_triangles);
                        model_instances = model_instances.max(scene_effects.instances.len() / INSTANCE);
                    }
                    if step == WARM {
                        let d = &scene_effects.draws;
                        println!("    draws: {} at half size, {} flown, {} cards, {} models, {} haze; {} card triangles", d.iter().filter(|d| d.low).count(), d.iter().filter(|d| d.flown).count(), d.iter().filter(|d| !d.flown && d.model.is_none()).count(), d.iter().filter(|d| d.model.is_some()).count(), d.iter().filter(|d| d.look.bend.is_some()).count(), scene_effects.vertices.len() / VERTEX / 3);
                    }
                    let sent = (scene_effects.vertices.len() + scene_effects.instances.len() + scene_effects.particles.len() + scene_effects.physics.len()) * 4;
                    let sent = sent + pooled.as_ref().map_or(0, |p| if p.full { p.records.len() * 4 } else { p.dirty.len() * crate::ui::effects::pool::RECORD * 4 });
                    let all = frame.particles + kept_count;
                    if step >= WARM {
                        sizes.push((all, sent));
                    }
                    particles = particles.max(all);
                    bytes = bytes.max(sent);
                    let view = gpu::View {
                        mesh,
                        positions: &mesh.positions,
                        normals: &mesh.normals,
                        tangents: &mesh.tangents,
                        pose: 1,
                        draws: draws.clone(),
                        cam: &cam,
                        rect,
                        lit: true,
                        cull: false,
                        wireframe: false,
                        dark: true,
                        key: super::super::norm([0.3, 0.4, -0.8]),
                        fill: cam.right,
                        up: [0.0, 0.0, -1.0],
                        flat_light: super::super::norm([0.3, 0.4, -0.8]),
                        centre,
                        target: centre,
                        radius,
                        reach: radius,
                        z_up: true,
                        floor: 0.0,
                        step: 100.0,
                        line: egui::Color32::GRAY,
                        effects: Some(scene_effects),
                        skinning: None,
                        extras: Vec::new(),
                        decals: Vec::new(),
                        lighting: None,
                    };
                    let scene = gpu::scene(view, |_| None);
                    lap(2, &mut cpu);
                    let mut encoder = state.device.create_command_encoder(&Default::default());
                    let slot = preview.slot_for(step as u64);
                    preview.render(&state.device, &state.queue, &mut encoder, slot, [width, height], &scene).unwrap();
                    state.queue.submit([encoder.finish()]);
                    lap(3, &mut cpu);
                    state.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                    lap(4, &mut cpu);
                    let marks = preview.profiler.as_mut().map(|p| p.read(&state.device)).unwrap_or_default();
                    if step >= WARM {
                        for (name, ms) in marks {
                            match gpu_times.iter_mut().find(|(n, _)| *n == name) {
                                Some((_, list)) => list.push(ms),
                                None => gpu_times.push((name, vec![ms])),
                            }
                        }
                    }
                }
                assert!(lock(&preview.status).failed.is_none(), "{:?}", lock(&preview.status).failed);
                let stats = |list: &[f64]| (list.iter().sum::<f64>() / list.len().max(1) as f64, list.iter().copied().fold(0.0, f64::max));
                let mean_particles = sizes.iter().map(|s| s.0).sum::<usize>() / sizes.len().max(1);
                println!("  {}: {mean_particles} particles on average, {particles} at most; {:.2} MB sent at most a frame; at most {model_instances} model particles of {most_model_triangles} triangles", match mode { "kept" => "the card keeps the particles", "full" => "kept, all at full size", "flown" => "the card flies them from birth", _ => "the processor makes the cards" }, bytes as f64 / 1e6);
                for (name, list) in cpu.iter().map(|(n, l)| (format!("cpu {n}"), l)).chain(gpu_times.iter().map(|(n, l)| (format!("gpu {n}"), l))) {
                    let (mean, max) = stats(list);
                    println!("    {name:<34} {mean:>7.3} ms  (max {max:.3})");
                }
            }
            if !covered.is_empty() {
                let mut looks: Vec<_> = covered.into_iter().collect();
                looks.sort_by(|a, b| b.1 .0.total_cmp(&a.1 .0));
                println!("  cards cover the picture {:.1} times over on average; the most:", looks.iter().map(|l| l.1 .0).sum::<f64>());
                for (label, (times, cards)) in looks.iter().take(6) {
                    println!("    {times:>6.2}x  {label} (at most {cards} cards)");
                }
            }
        }
    }

    /// `effects` at `now` with every particle made by the processor, cards and models alike.
    fn processor_effects(effects: &crate::ui::effects::Effects, skeleton: &crate::parsers::model::pose::Skeleton, cam: &Camera, now: f64) -> EffectScene {
        use crate::ui::effects::{sim, Shown};
        let clock = sim::Clock { clip: None, length: 0.0, looping: false, now };
        let frame = sim::frame(effects, skeleton, &clock, &mut sim::Poses::default());
        let shown = Shown { frame: &frame, looks: &effects.looks, meshes: &effects.meshes, pool: None };
        crate::ui::mesh_preview::MeshPreview::effect_scene(&shown, cam, false, &crate::ui::mesh_preview::Materials::new(), &mut Vec::new())
    }

    /// The effects of `effects` at `now` as the window draws them, the card keeping what it can in `pool` when given.
    fn kept_effects(effects: &crate::ui::effects::Effects, skeleton: &crate::parsers::model::pose::Skeleton, cam: &Camera, now: f64, pool: Option<&mut crate::ui::effects::pool::Pool>) -> EffectScene {
        use crate::ui::effects::{sim, Shown};
        let clock = sim::Clock { clip: None, length: 0.0, looping: false, now };
        let mut poses = sim::Poses::default();
        let kept = pool.as_ref().map_or(Vec::new(), |p| p.kept.clone());
        let frame = sim::frame_without(effects, skeleton, &clock, &mut poses, &kept);
        let pooled = pool.map(|p| p.update(effects, skeleton, &clock, &mut poses));
        let shown = Shown { frame: &frame, looks: &effects.looks, meshes: &effects.meshes, pool: pooled.as_ref() };
        crate::ui::mesh_preview::MeshPreview::effect_scene(&shown, cam, true, &crate::ui::mesh_preview::Materials::new(), &mut Vec::new())
    }

    /// The picture of a dark square with `effects` over it, drawn on `preview`.
    fn shoot_on(state: &egui_wgpu::RenderState, preview: &mut Preview, cam: &Camera, effects: EffectScene, name: &str) -> Shot {
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH as f32, HEIGHT as f32));
        let corner = |a: f32, b: f32| [0, 1, 2].map(|k| cam.right[k] * a + cam.up[k] * b);
        let mut mesh = empty();
        mesh.positions = vec![corner(-2.0, -2.0), corner(2.0, -2.0), corner(2.0, 2.0), corner(-2.0, 2.0)];
        mesh.normals = vec![cam.fwd.map(|v| -v); 4];
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        let mesh = mesh.finish();
        let view = gpu::View {
            mesh: &mesh,
            positions: &mesh.positions,
            normals: &mesh.normals,
            tangents: &mesh.tangents,
            pose: 1,
            draws: vec![Draw { first: 0, count: 6, material: None, tint: [0.1, 0.1, 0.1], darkest: 0.3, hidden: false }],
            cam,
            rect,
            lit: false,
            cull: false,
            wireframe: false,
            dark: true,
            key: cam.fwd.map(|v| -v),
            fill: cam.right,
            up: [0.0, 0.0, -1.0],
            flat_light: cam.fwd.map(|v| -v),
            centre: [0.0; 3],
            target: [0.0; 3],
            radius: 3.0,
            reach: 3.0,
            z_up: true,
            floor: f32::NAN,
            step: 1.0,
            line: egui::Color32::GRAY,
            effects: Some(effects),
            skinning: None,
            extras: Vec::new(),
            decals: Vec::new(),
            lighting: None,
        };
        let scene = gpu::scene(view, |_| None);
        Shot(capture_on(state, preview, &scene, [WIDTH, HEIGHT], name))
    }

    /// Fireball's surge cone, its model particles drawn by their material compiled with the engine's placing graphs, on
    /// a line of two bones from the ground to where a neck would be, a picture at each of several moments
    /// (`%TEMP%\ggpk_wgpu_cone_<ms>.png`). `cargo test --release --bin player-effects -- --ignored cone_frames_real_data --nocapture`
    #[test]
    #[ignore = "needs a graphics card and the game"]
    fn cone_frames_real_data() {
        use crate::ui::effects::{pool::Pool, sim, Anchor, Effects, Shown};
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        if !device_flies(&state) {
            return;
        }
        // `CONE_GRAPHS=0` draws the materials as the explorer does, from what it reads of their modules, uncompiled.
        let compiled = std::env::var("CONE_GRAPHS").map_or(true, |v| v != "0");
        crate::ui::effects::graph::ENABLED.store(compiled, std::sync::atomic::Ordering::Relaxed);
        let (reader, steam, index) = crate::parsers::real_install();
        let mut loader = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let pet = std::env::var("CONE_PET").unwrap_or_else(|_| "Metadata/Effects/Spells/spell_surges/FX/surgeWave_Fire_01.pet".to_string());
        // `CONE_ENV`: an area's `.env`, whose light and cubes the effect is drawn under, as in that area.
        let area: Option<Arc<Lighting>> = std::env::var("CONE_ENV").ok().map(|path| {
            let one = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
            let l = Lighting::load(&crate::ui::links::normalize(&path), &one).unwrap_or_else(|| panic!("{path}: no environment"));
            println!("environment {path}: light {:?}, brightness {}, ratio {}, cubes {} {}", l.env.light, l.env.env_brightness, l.env.direct_light_env_ratio, l.diffuse.is_some(), l.specular.is_some());
            Arc::new(l)
        });
        let mut effects = Effects::of_file(&pet, Anchor { bones: vec![(0, [0.0; 3]), (1, [0.0; 3])] }, &mut loader);
        // The cone alone, the emitters drawn as models; `CONE_ALL` keeps every emitter, to look at any effect.
        let all = std::env::var("CONE_ALL").is_ok();
        if !all {
            effects.emitters.retain(|e| e.mesh.is_some());
        }
        assert!(!effects.emitters.is_empty(), "{pet} has no emitter to draw");
        for e in &effects.emitters {
            let shaders: Vec<String> = e.looks.iter().map(|&l| effects.looks[l].shader.as_ref().map_or("no shader".to_string(), |s| format!("{} (model {})", s.0.path, if s.0.mesh.is_ok() { "compiled" } else { "not compiled" }))).collect();
            println!("emitter: face {} locks {:#x} life {:?} looks {:?}", e.face_lock, e.lock_flags, e.life, shaders);
        }
        // Up is -z: a root on the ground and a neck a metre and a half above it.
        let height = 150.0;
        let mut neck = crate::parsers::model::pose::IDENTITY;
        neck[3][2] = -height;
        let bone = |name: &str, child: Option<u8>, transform| crate::parsers::model::ast::Bone { sibling: None, child, transform, unk1: Some(0), name: name.into() };
        let ast = crate::parsers::model::ast::AstFile {
            header: crate::parsers::model::ast::Header { version: 12, num_bones: 2, unk1: 0, num_animations: 0, unk3: 0, unk4: 0, num_lights: 0 },
            bones: vec![bone("aux_position", Some(1), crate::parsers::model::pose::IDENTITY), bone("neck_jntBnd", None, neck)],
            lights: Vec::new(),
            animations: Vec::new(),
            bundle: None,
        };
        let skeleton = crate::parsers::model::pose::Skeleton::from_ast(&ast);
        if !effects.meshes.is_empty() {
            let pose = &skeleton.bind;
            let points: Vec<[f32; 3]> = effects.emitters[0].anchor.bones.iter().map(|(b, _)| [pose[*b][3][0], pose[*b][3][1], pose[*b][3][2]]).collect();
            let radius_at = |z0: f32| effects.meshes[0].corners.iter().filter(|c| (c.0[2] - z0).abs() < 5.0).map(|c| (c.0[0] * c.0[0] + c.0[1] * c.0[1]).sqrt()).fold(0.0f32, f32::max);
            let v_at = |z0: f32| effects.meshes[0].corners.iter().filter(|c| (c.0[2] - z0).abs() < 5.0).map(|c| c.1[1]).fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
            println!("mesh radius at z 0: {} (v {:?}), at z -50: {}, at z -100: {} (v {:?})", radius_at(0.0), v_at(0.0), radius_at(-50.0), radius_at(-100.0), v_at(-100.0));
            println!("bone points {points:?}; shape {:?}; size {:?}; mesh z from {:?}", effects.emitters[0].shape, effects.emitters[0].size, effects.meshes[0].corners.iter().map(|c| c.0[2]).fold((f32::MAX, f32::MIN), |(a, b), z| (a.min(z), b.max(z))));
        }
        // CONE_SCALE: the picture this many times larger, for passes such as the bloom that work in the screen's pixels.
        let scale: u32 = std::env::var("CONE_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
        let (width, height_px) = (320u32 * scale, 400u32 * scale);
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height_px as f32));
        let pitch = std::env::var("CONE_PITCH").ok().and_then(|v| v.parse().ok()).unwrap_or(0.05);
        let pose = navigate::Pose { yaw: 0.6, pitch, ..navigate::Pose::default() };
        // CONE_DISTANCE: how far the camera stands, for a small effect such as a hit.
        let distance: f32 = std::env::var("CONE_DISTANCE").ok().and_then(|v| v.parse().ok()).unwrap_or(1100.0);
        let cam = Camera::orbit(&pose, true, [0.0, 0.0, -height * 0.5], distance, rect);
        println!("camera up {:?} (the neck is at -z), right {:?}, forward {:?}", cam.up, cam.right, cam.fwd);
        // The textures the draws name, read as the window reads them.
        let mut materials = crate::ui::mesh_preview::Materials::new();
        let scene_at = |pool: &mut Pool, now: f64, materials: &crate::ui::mesh_preview::Materials, wanted: &mut Vec<String>| {
            let clock = sim::Clock { clip: None, length: 0.0, looping: false, now };
            let mut poses = sim::Poses::default();
            let frame = sim::frame_without(&effects, &skeleton, &clock, &mut poses, &pool.kept.clone());
            let pooled = pool.update(&effects, &skeleton, &clock, &mut poses);
            let shown = Shown { frame: &frame, looks: &effects.looks, meshes: &effects.meshes, pool: Some(&pooled) };
            crate::ui::mesh_preview::MeshPreview::effect_scene(&shown, &cam, true, materials, wanted)
        };
        // The textures of every moment's draws: a flash that lives a tenth of a second is gone by a later one.
        let mut wanted = Vec::new();
        let mut asking = Pool::new(&effects);
        // `CONE_SPAN`: the seconds the pictures cover, one by default.
        let span: f64 = std::env::var("CONE_SPAN").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
        let steps = (60.0 * span).round() as usize;
        for step in 0..=steps {
            let _ = scene_at(&mut asking, step as f64 / 60.0, &materials, &mut wanted);
        }
        wanted.sort();
        wanted.dedup();
        println!("textures wanted {wanted:?}");
        for (name, material) in crate::ui::content_view::fetch_mesh_textures(reader.as_ref(), &index, steam.as_ref(), &Default::default(), wanted) {
            materials.insert(name, material.map(Arc::new));
        }
        // A dark wall behind the bones.
        let corner = |a: f32, b: f32| [0, 1, 2].map(|k| cam.right[k] * a + cam.up[k] * b + cam.fwd[k] * 300.0 - if k == 2 { height * 0.5 } else { 0.0 });
        let mut wall = empty();
        wall.positions = vec![corner(-600.0, -600.0), corner(600.0, -600.0), corner(600.0, 600.0), corner(-600.0, 600.0)];
        wall.normals = vec![cam.fwd.map(|v| -v); 4];
        wall.indices = vec![0, 1, 2, 0, 2, 3];
        let wall = wall.finish();
        // A green marker at the neck, to read which way the picture is up.
        let mut marker = empty();
        let mark = |a: f32, b: f32| [0, 1, 2].map(|k| cam.right[k] * a + cam.up[k] * b - cam.fwd[k] * 150.0);
        marker.positions = vec![mark(-6.0, -6.0), mark(6.0, -6.0), mark(6.0, 6.0), mark(-6.0, 6.0)];
        marker.normals = vec![cam.fwd.map(|v| -v); 4];
        marker.indices = vec![0, 1, 2, 0, 2, 3];
        let marker = marker.finish();
        let mut at_neck = crate::parsers::model::pose::IDENTITY;
        at_neck[3][2] = -height;
        let at_neck = [at_neck, crate::parsers::model::pose::IDENTITY];
        let mut pool = Pool::new(&effects);
        let mut preview = Preview::new(&state, Status::default());
        let moments = [0.05, 0.15, 0.3, 0.45, 0.6, 0.8, 1.0].map(|m| m * span);
        let mut lit = Vec::new();
        for step in 0..=steps {
            let now = step as f64 / 60.0;
            let shoot = moments.iter().any(|m| (m - now).abs() < 1e-3 + 0.5 / 60.0 && (m - now) >= -0.5 / 60.0);
            let effects_scene = scene_at(&mut pool, now, &materials, &mut Vec::new());
            if !shoot {
                continue;
            }
            let runs: Vec<(usize, Option<usize>, bool)> = effects_scene.pool.as_ref().map_or(Vec::new(), |p| p.runs.iter().map(|r| (r.count, r.model, effects.looks[r.look].shader.is_some())).collect());
            println!("t {now:.2}: draws {:?}, pool runs (count, model, compiled) {runs:?}", effects_scene.draws.iter().map(|d| (d.count, d.model, d.pooled)).collect::<Vec<_>>());
            let view = gpu::View {
                mesh: &wall,
                positions: &wall.positions,
                normals: &wall.normals,
                tangents: &wall.tangents,
                pose: 1,
                draws: vec![Draw { first: 0, count: 6, material: None, tint: [0.05, 0.05, 0.06], darkest: 0.3, hidden: false }],
                cam: &cam,
                rect,
                lit: false,
                cull: false,
                wireframe: false,
                dark: true,
                key: cam.fwd.map(|v| -v),
                fill: cam.right,
                up: [0.0, 0.0, -1.0],
                flat_light: cam.fwd.map(|v| -v),
                centre: [0.0, 0.0, -height * 0.5],
                target: [0.0, 0.0, -height * 0.5],
                radius: 300.0,
                reach: 300.0,
                z_up: true,
                floor: f32::NAN,
                step: 100.0,
                line: egui::Color32::GRAY,
                effects: Some(effects_scene),
                skinning: None,
                extras: vec![gpu::Extra { mesh: &marker, draws: vec![Draw { first: 0, count: 6, material: None, tint: [0.1, 0.9, 0.1], darkest: 0.3, hidden: false }], placed: &at_neck }],
                decals: Vec::new(),
                lighting: area.clone(),
            };
            let scene = gpu::scene(view, |_| None);
            let pixels = capture_on(&state, &mut preview, &scene, [width, height_px], &format!("cone_{:04}", (now * 1000.0).round() as u32));
            // `CONE_SHOTS`: a folder each picture is kept in too, named after the effect.
            if let Ok(dir) = std::env::var("CONE_SHOTS") {
                let name = pet.rsplit('/').next().unwrap_or("effect").trim_end_matches(".pet");
                let from = std::env::temp_dir().join(format!("ggpk_wgpu_cone_{:04}.png", (now * 1000.0).round() as u32));
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::copy(&from, std::path::Path::new(&dir).join(format!("{name}_{:04}.png", (now * 1000.0).round() as u32)));
            }
            // Rows that are brighter than the wall, top to bottom, to read the cone's shape from.
            let row_lit = |y: u32| (0..width).filter(|&x| pixels[((y * width + x) * 4) as usize..][..3].iter().any(|&c| c > 40)).count();
            let rows: Vec<usize> = (0..height_px).step_by(25).map(row_lit).collect();
            let brightest = pixels.chunks(4).filter(|p| p[1] <= p[0].max(p[2]) + 4).map(|p| p[0].max(p[1]).max(p[2])).max().unwrap_or(0);
            println!("t {now:.2}: lit pixels by row {rows:?}, brightest {brightest}");
            lit.push(rows.iter().sum::<usize>());
        }
        assert!(lit.iter().any(|&n| n > 0), "the cone draws nothing");
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn kept_particles_flown_on_frame_by_frame_land_where_they_would_from_birth() {
        use crate::parsers::effects::curve::Curve;
        use crate::ui::effects::pool::Pool;
        use crate::ui::effects::spec::{Count, Emitter};
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        if !device_flies(&state) {
            return;
        }
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH as f32, HEIGHT as f32));
        let cam = Camera::orbit(&navigate::Pose::default(), true, [0.0; 3], 10.0, rect);
        // Thirty a second from in front of the middle, sent right and pulled up, each living one to two seconds.
        let emitter = Emitter {
            count: Count::Rate(Curve::constant(30.0)),
            continuous: true,
            cycle: 1.0,
            life: [1.0, 2.0],
            looks: vec![0],
            card: 0.2,
            size: Curve::constant(1.0),
            along: Curve::constant(0.0),
            world: Some([0, 1, 2].map(|k| Curve::constant(cam.right[k] * 0.8 - cam.up[k] * 0.6))),
            accel: cam.up.map(|v| v * 0.6),
            when: crate::ui::effects::When::Always,
            anchor: crate::ui::effects::Anchor { bones: vec![(0, [0, 1, 2].map(|k| -cam.right[k] - cam.fwd[k]))] },
            ..Emitter::default()
        };
        let mut look = Look { lit: false, blend: Blend::Additive, ..Look::default() };
        look.alpha_life = Some(Curve::constant(1.0));
        let effects = crate::ui::effects::Effects { looks: vec![look], emitters: vec![emitter], ..crate::ui::effects::Effects::default() };
        let ast = crate::parsers::model::ast::AstFile {
            header: crate::parsers::model::ast::Header { version: 12, num_bones: 1, unk1: 0, num_animations: 0, unk3: 0, unk4: 0, num_lights: 0 },
            bones: vec![crate::parsers::model::ast::Bone { sibling: None, child: None, transform: crate::parsers::model::pose::IDENTITY, unk1: Some(0), name: "root".into() }],
            lights: Vec::new(),
            animations: Vec::new(),
            bundle: None,
        };
        let skeleton = crate::parsers::model::pose::Skeleton::from_ast(&ast);
        let end = 4.0;
        // Kept on one preview and flown on a sixtieth at a time for a second.
        let mut pool = Pool::new(&effects);
        let mut preview = Preview::new(&state, Status::default());
        let mut stepped = None;
        for step in 0..=60 {
            let now = end - 1.0 + step as f64 / 60.0;
            let scene = kept_effects(&effects, &skeleton, &cam, now, Some(&mut pool));
            assert_eq!(scene.pool.as_ref().map(|p| p.full), Some(step == 0));
            stepped = Some(shoot_on(&state, &mut preview, &cam, scene, "kept_stepped"));
        }
        let stepped = stepped.unwrap();
        // The same moment started afresh, and as the card flew them from birth before it kept them.
        let fresh = shoot_on(&state, &mut Preview::new(&state, Status::default()), &cam, kept_effects(&effects, &skeleton, &cam, end, Some(&mut Pool::new(&effects))), "kept_fresh");
        let flown = shoot_on(&state, &mut Preview::new(&state, Status::default()), &cam, kept_effects(&effects, &skeleton, &cam, end, None), "kept_flown");
        let plain = shoot_on(&state, &mut Preview::new(&state, Status::default()), &cam, EffectScene { vertices: Vec::new(), instances: Vec::new(), particles: Vec::new(), physics: Vec::new(), models: Arc::from(Vec::new()), draws: Vec::new(), time: 0.0, pool: None }, "kept_plain");
        let differ = |a: &Shot, b: &Shot, by: u8| a.0.chunks(4).zip(b.0.chunks(4)).filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > by)).count();
        let lit = differ(&stepped, &plain, 10);
        println!("lit {lit}, stepped against fresh {}, against flown from birth {}", differ(&stepped, &fresh, 12), differ(&stepped, &flown, 24));
        assert!(lit > 60, "the particles cover only {} pixels", lit);
        assert!(differ(&stepped, &fresh, 12) * 50 < lit, "flown on frame by frame, {} of {} pixels differ from starting afresh", differ(&stepped, &fresh, 12), lit);
        assert!(differ(&stepped, &flown, 24) * 10 < lit, "{} of {} pixels differ from the particles flown from birth", differ(&stepped, &flown, 24), lit);
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn kept_particles_on_their_bones_and_as_models_land_where_the_processor_puts_them() {
        use crate::parsers::effects::curve::Curve;
        use crate::ui::effects::pool::Pool;
        use crate::ui::effects::spec::{Count, Emitter, Face, Shape};
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        if !device_flies(&state) {
            return;
        }
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH as f32, HEIGHT as f32));
        let cam = Camera::orbit(&navigate::Pose::default(), true, [0.0; 3], 10.0, rect);
        let toward = |a: f32, b: f32, c: f32| [0, 1, 2].map(|k| cam.right[k] * a + cam.up[k] * b + cam.fwd[k] * c);
        // A bone turned a third of a right angle about the camera's axis and moved a little, so its frame is not the world's.
        let (c, s) = (0.5f32.cos(), 0.5f32.sin());
        let [x, y, z] = [toward(c, s, 0.0), toward(-s, c, 0.0), toward(0.0, 0.0, 1.0)];
        let t = toward(0.2, -0.1, -1.0);
        let transform = [[x[0], x[1], x[2], 0.0], [y[0], y[1], y[2], 0.0], [z[0], z[1], z[2], 0.0], [t[0], t[1], t[2], 1.0]];
        let ast = crate::parsers::model::ast::AstFile {
            header: crate::parsers::model::ast::Header { version: 12, num_bones: 1, unk1: 0, num_animations: 0, unk3: 0, unk4: 0, num_lights: 0 },
            bones: vec![crate::parsers::model::ast::Bone { sibling: None, child: None, transform, unk1: Some(0), name: "root".into() }],
            lights: Vec::new(),
            animations: Vec::new(),
            bundle: None,
        };
        let skeleton = crate::parsers::model::pose::Skeleton::from_ast(&ast);
        let constant = |v: [f32; 3]| v.map(Curve::constant);
        // Cards along a line between two points of the bone, sent out from it, in its frame and in the world's.
        let along_bone = Emitter {
            count: Count::Rate(Curve::constant(30.0)),
            continuous: true,
            cycle: 1.0,
            life: [1.0, 2.0],
            looks: vec![0],
            card: 0.15,
            size: Curve::constant(1.0),
            shape: Shape::Line { from: [0.0, 0.3], to: [0.7, 1.0], radius: 0.2 },
            along: Curve::constant(0.3),
            cone: 0.4,
            local: Some(constant([0.3, 0.2, 0.0])),
            world: Some(constant(toward(0.1, -0.2, 0.0))),
            offset: [[-0.1, 0.1], [0.0, 0.2], [0.0, 0.0]],
            accel: cam.up.map(|v| v * 0.3),
            locked: true,
            when: crate::ui::effects::When::Always,
            anchor: crate::ui::effects::Anchor { bones: vec![(0, [-1.2, -0.6, 0.0]), (0, [0.0, 0.3, 0.0]), (0, [1.0, -0.4, 0.0])] },
            ..Emitter::default()
        };
        // Tumbling triangles from a sphere about the bone, one emitter on it and one that leaves it.
        let models = |locked: bool, face: Face| Emitter {
            count: Count::Rate(Curve::constant(12.0)),
            continuous: true,
            cycle: 1.0,
            life: [1.0, 2.0],
            looks: vec![1],
            card: 1.0,
            size: Curve::constant(0.25),
            shape: Shape::Sphere { radius: 0.8, filled: 1.0 },
            along: Curve::constant(0.4),
            mesh: Some(0),
            tumble: true,
            face,
            locked,
            when: crate::ui::effects::When::Always,
            anchor: crate::ui::effects::Anchor { bones: vec![(0, if locked { [1.2, 1.0, 0.0] } else { [-1.4, 1.0, 0.0] })] },
            ..Emitter::default()
        };
        let mut look = Look { lit: false, blend: Blend::Additive, ..Look::default() };
        look.alpha_life = Some(Curve::constant(1.0));
        let mut solid = Look { lit: false, blend: Blend::Alpha, ..Look::default() };
        solid.alpha_life = Some(Curve::constant(1.0));
        let triangle = crate::ui::effects::ParticleMesh {
            corners: vec![([-1.0, -1.0, 0.0], [0.0, 1.0]), ([1.0, -1.0, 0.0], [1.0, 1.0]), ([0.0, 1.0, 0.0], [0.5, 0.0])],
            normals: vec![[0.0, 0.0, 1.0]; 3],
        };
        let effects = crate::ui::effects::Effects {
            looks: vec![look, solid],
            emitters: vec![along_bone, models(true, Face::Camera), models(false, Face::Ground)],
            meshes: Arc::from(vec![triangle]),
            ..crate::ui::effects::Effects::default()
        };
        let end = 4.0;
        let mut pool = Pool::new(&effects);
        let mut preview = Preview::new(&state, Status::default());
        let mut kept = None;
        for step in 0..=30 {
            let now = end - 0.5 + step as f64 / 60.0;
            let scene = kept_effects(&effects, &skeleton, &cam, now, Some(&mut pool));
            assert!(scene.draws.iter().all(|d| d.pooled), "everything is kept");
            kept = Some(shoot_on(&state, &mut preview, &cam, scene, "kept_bones"));
        }
        let kept = kept.unwrap();
        let processor = shoot_on(&state, &mut Preview::new(&state, Status::default()), &cam, processor_effects(&effects, &skeleton, &cam, end), "kept_bones_processor");
        let plain = shoot_on(&state, &mut Preview::new(&state, Status::default()), &cam, EffectScene { vertices: Vec::new(), instances: Vec::new(), particles: Vec::new(), physics: Vec::new(), models: Arc::from(Vec::new()), draws: Vec::new(), time: 0.0, pool: None }, "kept_bones_plain");
        let differ = |a: &Shot, b: &Shot, by: u8| a.0.chunks(4).zip(b.0.chunks(4)).filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > by)).count();
        let (lit, drawn) = (differ(&kept, &plain, 10), differ(&processor, &plain, 10));
        let apart = differ(&kept, &processor, 24);
        println!("kept lit {lit}, processor lit {drawn}, apart {apart}");
        assert!(drawn > 300, "the processor's particles cover only {} pixels", drawn);
        assert!(apart * 20 < drawn, "{} of {} pixels differ from the processor's particles", apart, drawn);
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn big_kept_cards_at_half_size_look_as_they_do_at_full_size_and_hide_behind_the_scene() {
        use crate::parsers::effects::curve::Curve;
        use crate::ui::effects::pool::Pool;
        use crate::ui::effects::spec::{Count, Emitter, Shape};
        let Some(state) = render_state() else {
            eprintln!("no graphics card; skipped");
            return;
        };
        if !device_flies(&state) {
            return;
        }
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH as f32, HEIGHT as f32));
        let cam = Camera::orbit(&navigate::Pose::default(), true, [0.0; 3], 10.0, rect);
        let ast = crate::parsers::model::ast::AstFile {
            header: crate::parsers::model::ast::Header { version: 12, num_bones: 1, unk1: 0, num_animations: 0, unk3: 0, unk4: 0, num_lights: 0 },
            bones: vec![crate::parsers::model::ast::Bone { sibling: None, child: None, transform: crate::parsers::model::pose::IDENTITY, unk1: Some(0), name: "root".into() }],
            lights: Vec::new(),
            animations: Vec::new(),
            bundle: None,
        };
        let skeleton = crate::parsers::model::pose::Skeleton::from_ast(&ast);
        let plain = shoot_on(&state, &mut Preview::new(&state, Status::default()), &cam, EffectScene { vertices: Vec::new(), instances: Vec::new(), particles: Vec::new(), physics: Vec::new(), models: Arc::from(Vec::new()), draws: Vec::new(), time: 0.0, pool: None }, "low_plain");
        let differ = |a: &Shot, b: &Shot, by: u8| a.0.chunks(4).zip(b.0.chunks(4)).filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > by)).count();
        // Soft puffs from a sphere about the middle, half in front of the square and half behind it; then bright
        // solid cards just behind it, whose edge the square cuts.
        for (name, behind, alpha, soft) in [("mixed", 0.0, 0.5, true), ("edge", 1.0, 1.0, false)] {
            let emitter = Emitter {
                count: Count::Rate(Curve::constant(20.0)),
                continuous: true,
                cycle: 1.0,
                life: [1.0, 2.0],
                looks: vec![0],
                card: 4.0,
                size: Curve::constant(1.0),
                shape: Shape::Sphere { radius: 1.5, filled: 1.0 },
                along: Curve::constant(0.2),
                when: crate::ui::effects::When::Always,
                anchor: crate::ui::effects::Anchor { bones: vec![(0, cam.fwd.map(|v| v * behind))] },
                ..Emitter::default()
            };
            let mut look = Look { lit: false, blend: Blend::Alpha, soft_edge: soft, ..Look::default() };
            look.alpha_life = Some(Curve::constant(alpha));
            let effects = crate::ui::effects::Effects { looks: vec![look], emitters: vec![emitter], ..crate::ui::effects::Effects::default() };
            let half = kept_effects(&effects, &skeleton, &cam, 4.0, Some(&mut Pool::new(&effects)));
            assert!(half.draws.iter().all(|d| d.low), "cards this big are drawn at half size");
            let mut full = kept_effects(&effects, &skeleton, &cam, 4.0, Some(&mut Pool::new(&effects)));
            full.draws.iter_mut().for_each(|d| d.low = false);
            let half = shoot_on(&state, &mut Preview::new(&state, Status::default()), &cam, half, &format!("low_{name}_half"));
            let full = shoot_on(&state, &mut Preview::new(&state, Status::default()), &cam, full, &format!("low_{name}_full"));
            let lit = differ(&full, &plain, 10);
            let apart = differ(&half, &full, 24);
            println!("{name}: lit {lit}, half size against full size {apart}, by more than 2: {}", differ(&half, &full, 2));
            assert!(lit > 1000, "the cards cover only {} pixels", lit);
            assert!(apart * 20 < lit, "{} of {} pixels differ between half and full size", apart, lit);
        }
    }


    #[test]
    #[ignore = "needs a graphics card"]
    fn the_window_reads_timings_a_few_pictures_late_without_waiting() {
        let Some(state) = render_state_with(|a| Profiler::features(a).unwrap_or_default()) else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let mut preview = Preview::new(&state, Status::default());
        if !lock(&preview.status).can_measure {
            eprintln!("the card cannot time its passes; skipped");
            return;
        }
        lock(&preview.status).measure = true;
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(WIDTH as f32, HEIGHT as f32));
        let cam = Camera::orbit(&navigate::Pose::default(), true, [0.0; 3], 10.0, rect);
        let mut mesh = empty();
        mesh.positions = vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0]];
        mesh.normals = vec![[0.0, 0.0, -1.0]; 3];
        mesh.indices = vec![0, 1, 2];
        let mesh = mesh.finish();
        let view = || gpu::View {
            cam: &cam,
            mesh: &mesh,
            positions: &mesh.positions,
            normals: &mesh.normals,
            tangents: &mesh.tangents,
            pose: 1,
            draws: vec![Draw { first: 0, count: 3, material: None, tint: [0.5, 0.5, 0.5], darkest: 0.3, hidden: false }],
            rect,
            lit: true,
            cull: false,
            wireframe: false,
            dark: true,
            key: [0.0, 0.0, -1.0],
            fill: cam.right,
            up: [0.0, 0.0, -1.0],
            flat_light: [0.0, 0.0, -1.0],
            centre: [0.0; 3],
            target: [0.0; 3],
            radius: 3.0,
            reach: 3.0,
            z_up: true,
            floor: 0.0,
            step: 1.0,
            line: egui::Color32::GRAY,
            effects: None,
            skinning: None,
            extras: Vec::new(),
            decals: Vec::new(),
            lighting: None,
        };
        // As egui does: one picture a pass, the pass's work sent, and the card never waited for.
        let mut read_after = None;
        for pass in 1..=30u64 {
            let scene = gpu::scene(view(), |_| None);
            let mut encoder = state.device.create_command_encoder(&Default::default());
            let slot = preview.slot_for(pass);
            preview.render(&state.device, &state.queue, &mut encoder, slot, [WIDTH, HEIGHT], &scene).unwrap();
            state.queue.submit([encoder.finish()]);
            if read_after.is_none() && preview.profiler.as_ref().is_some_and(|p| !p.latest.is_empty()) {
                read_after = Some(pass);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(lock(&preview.status).failed.is_none(), "{:?}", lock(&preview.status).failed);
        let latest = preview.profiler.as_ref().map(|p| p.latest.clone()).unwrap_or_default();
        println!("first read after {read_after:?} pictures: {latest:?}");
        assert!(read_after.is_some(), "no timings came back");
        assert!(latest.iter().any(|(name, _)| *name == "models"), "{latest:?}");
        assert!(latest.iter().all(|(_, ms)| (0.0..1000.0).contains(ms)), "{latest:?}");
    }

    /// A real scene's doodad effects play as the hideout view plays them, every copy at its place: seen from near the
    /// first copy that plays any, the picture with them differs from the one without, and what the card spends on them
    /// is printed. Into `%TEMP%\ggpk_wgpu_scene_effects*.png`; `SCENE` picks another `.hideout` or `.dgr`.
    #[test]
    #[ignore = "needs a graphics card and the game files"]
    fn a_real_scenes_doodad_effects_draw() {
        use crate::ui::effects::{pool::Pool, sim, Shown};
        use crate::ui::mesh_preview::MeshPreview;
        let Some(state) = render_state_with(|a| Profiler::features(a).unwrap_or_default()) else {
            eprintln!("no graphics card; skipped");
            return;
        };
        let (reader, steam, index) = crate::parsers::real_install();
        let one = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let many = |paths: &[String]| crate::bundles::extract::extract_many(paths, &index, reader.as_ref(), steam.as_ref());
        let schema: Option<crate::dat::schema::Schema> = std::fs::read_to_string(crate::settings::AppSettings::get_app_data_dir().join("schema.min.json")).ok().and_then(|t| serde_json::from_str(&t).ok());
        let files = crate::ui::hideout_viewer::Files { one: &one, many: &many, schema: schema.as_ref() };
        let path = std::env::var("SCENE").unwrap_or_else(|_| "metadata/terrain/hideouts/prison/decoration.hideout".to_string());
        let hideout = if path.ends_with(".dgr") { crate::ui::hideout_viewer::Hideout::level(&path, &files) } else { crate::ui::hideout_viewer::Hideout::load(&path, &files) };
        let ground = hideout.ground.as_ref().expect("the scene has ground");
        let effects = hideout.effects.as_ref().expect("the scene's doodads play effects");
        println!("{path}: {} emitters and {} trails on {} copies of {} models", effects.effects.emitters.len(), effects.effects.trails.len(), effects.copies, effects.models);
        // Near the first copy that plays, a little above it and looking down at it.
        let bone = effects.effects.emitters.first().and_then(|e| e.anchor.bones.first()).map_or(0, |b| b.0);
        let spot = [0, 1, 2].map(|k| effects.skeleton.bind[bone][3][k]);
        let (width, height) = (1280u32, 720u32);
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height as f32));
        let pose = navigate::Pose { yaw: 0.785, pitch: 0.6, zoom: 1.0, focus: spot };
        let cam = Camera::orbit(&pose, true, spot, 700.0, rect);
        let clock = |step: usize| sim::Clock { clip: None, length: 0.0, looping: false, now: 10.0 + step as f64 / 60.0 };
        // The textures the scene and its effects sample, as the window would load them.
        let mut wanted: Vec<String> = ground.materials.iter().flatten().cloned().collect();
        wanted.extend(hideout.ground_sets.iter().chain(&hideout.doodads).flat_map(|d| d.mesh.materials.iter().flatten().cloned()));
        let mut poses = sim::Poses::default();
        let frame = sim::frame(&effects.effects, &effects.skeleton, &clock(0), &mut poses);
        MeshPreview::effect_scene(&Shown { frame: &frame, looks: &effects.effects.looks, meshes: &effects.effects.meshes, pool: None }, &cam, false, &crate::ui::mesh_preview::Materials::new(), &mut wanted);
        wanted.sort();
        wanted.dedup();
        let materials: super::super::Materials = crate::ui::content_view::fetch_mesh_textures(reader.as_ref(), &index, steam.as_ref(), &Default::default(), wanted).into_iter().map(|(p, m)| (p, m.map(Arc::new))).collect();
        let draws: Vec<Draw> = ground
            .shapes
            .iter()
            .enumerate()
            .map(|(i, (_, start, count))| {
                let material = ground.materials.get(i).cloned().flatten().and_then(|m| materials.get(&m).cloned().flatten());
                let (tint, darkest) = super::super::surface_tint(material.as_ref().is_some_and(|m| m.colour.is_some()), true, super::super::shape_color(i, true));
                Draw { first: start * 3, count: count * 3, hidden: material.as_ref().is_some_and(|m| m.hidden), material, tint, darkest }
            })
            .collect();
        let view = |effects: Option<gpu::EffectScene>| {
            let mut asked = Vec::new();
            let key = hideout.lighting.as_ref().map_or_else(|| super::super::norm([0.3, 0.4, -0.85]), |l| l.env.toward_light());
            gpu::scene(
                gpu::View {
                    mesh: ground,
                    positions: &ground.positions,
                    normals: &ground.normals,
                    tangents: &ground.tangents,
                    pose: 1,
                    draws: draws.clone(),
                    cam: &cam,
                    rect,
                    lit: true,
                    cull: false,
                    wireframe: false,
                    dark: true,
                    key,
                    fill: cam.right,
                    up: [0.0, 0.0, -1.0],
                    flat_light: key,
                    centre: spot,
                    target: spot,
                    radius: 700.0,
                    reach: 7000.0,
                    z_up: true,
                    floor: f32::NAN,
                    step: 1.0,
                    line: egui::Color32::GRAY,
                    effects,
                    skinning: None,
                    extras: hideout.ground_sets.iter().chain(&hideout.doodads).map(|d| gpu::Extra { mesh: &d.mesh, draws: super::super::extra_draws(&d.mesh, true, true, true, &materials, &mut asked), placed: &d.placed }).collect(),
                    decals: super::super::decal_draws(&hideout.decals, true, &materials, &mut asked),
                    lighting: hideout.lighting.clone(),
                },
                |_| None,
            )
        };
        let without = capture(&state, &view(None), [width, height], "scene_effects_off");
        // A second of pictures, the pool kept from one to the next as the window keeps it.
        let mut preview = Preview::new(&state, Status::default());
        lock(&preview.status).measure = true;
        let mut pool = Pool::new(&effects.effects);
        let mut times: Vec<(&'static str, Vec<f64>)> = Vec::new();
        let (mut cpu, mut particles) = (Vec::new(), 0);
        const FRAMES: usize = 60;
        let mut with = Vec::new();
        for step in 0..=FRAMES {
            let started = std::time::Instant::now();
            let left = sim::frame_without(&effects.effects, &effects.skeleton, &clock(step), &mut poses, &pool.kept);
            let kept = pool.update(&effects.effects, &effects.skeleton, &clock(step), &mut poses);
            let shown = Shown { frame: &left, looks: &effects.effects.looks, meshes: &effects.effects.meshes, pool: Some(&kept) };
            let scene = view(Some(MeshPreview::effect_scene(&shown, &cam, true, &materials, &mut Vec::new())));
            cpu.push(started.elapsed().as_secs_f64() * 1000.0);
            particles = particles.max(left.particles + kept.runs.iter().map(|r| r.count).sum::<usize>());
            if step == FRAMES {
                with = capture_on(&state, &mut preview, &scene, [width, height], "scene_effects_on");
                break;
            }
            let mut encoder = state.device.create_command_encoder(&Default::default());
            let slot = preview.slot_for(step as u64);
            preview.render(&state.device, &state.queue, &mut encoder, slot, [width, height], &scene).unwrap();
            state.queue.submit([encoder.finish()]);
            state.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            for (name, ms) in preview.profiler.as_mut().map(|p| p.read(&state.device)).unwrap_or_default() {
                match times.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, list)) => list.push(ms),
                    None => times.push((name, vec![ms])),
                }
            }
        }
        let mean = |list: &[f64]| list.iter().sum::<f64>() / list.len().max(1) as f64;
        println!("{particles} particles at most; the processor: {:.2} ms a picture (effects and the scene's description)", mean(&cpu[1..]));
        for (name, list) in &times {
            println!("    {name:<20} {:.3} ms", mean(list));
        }
        let changed = without.as_chunks::<4>().0.iter().zip(with.as_chunks::<4>().0).filter(|(a, b)| (0..3).any(|k| a[k].abs_diff(b[k]) > 24)).count();
        println!("{changed} pixels changed by the effects");
        assert!(changed > 200, "the effects change only {changed} pixels");
    }
}
