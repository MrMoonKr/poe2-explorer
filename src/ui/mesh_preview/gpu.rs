//! What the graphics card draws for one preview picture: geometry, moving vertices, draws, camera and light matrices, floor and effects,
//! built from the software picture's camera, lights and materials and handed to `wgpu_view`.

use super::{Camera, Material, MeshData};
use crate::ui::effects::look::{Blend, Look};
use crate::ui::effects::ParticleMesh;
use eframe::egui::{self, Color32, Rect};
use crate::parsers::model::pose::Mat4;
use std::sync::Arc;

/// Floats per vertex in the buffer that moves with the pose: position, normal, tangent.
pub(super) const MOVING: usize = 10;

/// The pose number of a skinned mesh's bind pose, sent once when the card moves the vertices itself.
pub(super) const BIND_POSE: u64 = u64::MAX;

/// The matrix that leaves every point where it is.
pub(super) const IDENTITY: Mat4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

/// One run of triangles drawn with one material.
#[derive(Clone)]
pub(super) struct Draw {
    pub first: usize,
    pub count: usize,
    pub material: Option<Arc<Material>>,
    pub tint: [f32; 3],
    pub darkest: f32,
    pub hidden: bool,
}

/// A run of effect triangles drawn in one look, with the texture each of its layers samples.
pub(super) struct EffectDraw {
    pub first: usize,
    pub count: usize,
    /// The particle model each instance in the run is drawn as, or `None` for a run of card vertices.
    pub model: Option<usize>,
    /// A run of `particles` the card flies, sorts and turns into cards itself, rather than card vertices.
    pub flown: bool,
    /// A run of the particles the card keeps from frame to frame (`EffectScene::pool`), in the order it sorts them.
    pub pooled: bool,
    /// Drawn at half size and laid over the picture afterwards: big cards that cover much of it.
    pub low: bool,
    pub blend: Blend,
    pub look: Look,
    pub cells: [f32; 2],
    pub textures: Vec<Option<Arc<Material>>>,
    /// The textures the look's compiled shader samples (`Look::shader`), in its order.
    pub shader_textures: Vec<Option<Arc<Material>>>,
}

/// The effects for one picture: cards as `effects::sim::VERTEX` floats a vertex, model particles as `INSTANCE` floats each.
pub(super) struct EffectScene {
    pub vertices: Vec<f32>,
    pub instances: Vec<f32>,
    /// Cards the card flies itself, `effects::sim::PARTICLE` floats each, and each emitter's motion, `PHYSICS` floats each.
    pub particles: Vec<f32>,
    pub physics: Vec<f32>,
    pub models: Arc<[ParticleMesh]>,
    pub draws: Vec<EffectDraw>,
    pub time: f32,
    /// The particles the card keeps from frame to frame, when the device flies particles.
    pub pool: Option<crate::ui::effects::pool::Frame>,
}

/// What one picture is drawn from, borrowed from the preview.
pub(super) struct View<'a> {
    pub mesh: &'a MeshData,
    pub positions: &'a [[f32; 3]],
    pub normals: &'a [[f32; 3]],
    pub tangents: &'a [[f32; 4]],
    pub pose: u64,
    pub draws: Vec<Draw>,
    pub cam: &'a Camera,
    pub rect: Rect,
    pub lit: bool,
    pub cull: bool,
    pub wireframe: bool,
    pub dark: bool,
    pub key: [f32; 3],
    pub fill: [f32; 3],
    pub up: [f32; 3],
    pub flat_light: [f32; 3],
    pub centre: [f32; 3],
    /// The point the camera turns about.
    pub target: [f32; 3],
    pub radius: f32,
    /// How far from the centre the shadow has to reach.
    pub reach: f32,
    pub z_up: bool,
    pub floor: f32,
    pub step: f32,
    pub line: Color32,
    pub effects: Option<EffectScene>,
    /// For a skinned mesh the card moves itself: one matrix per bone, carrying its bind-pose vertices (`positions` above) into the pose.
    pub skinning: Option<&'a [Mat4]>,
    /// Other still models drawn with this one, each as many times as it has places.
    pub extras: Vec<Extra<'a>>,
    pub decals: Vec<DecalDraw>,
    /// The area's light and environment cubes, in place of the preview's own lights.
    pub lighting: Option<Arc<super::lighting::Lighting>>,
}

/// Floats per decal on the card: the box's axes and centre, the rows that take a world point into the box, then its piece
/// of the texture and whether it takes the light.
pub(super) const DECAL: usize = 32;

/// Decals of one material and blend.
pub(super) struct DecalDraw {
    pub material: Arc<Material>,
    pub multiply: bool,
    pub instances: Vec<f32>,
}

/// One decal as the card reads it: the box from the unit cube to the world, and back.
pub(super) fn decal_instance(decal: &super::Decal) -> [f32; DECAL] {
    let m = decal.to_world;
    let axes = [[m[0][0], m[0][1], m[0][2]], [m[1][0], m[1][1], m[1][2]], [m[2][0], m[2][1], m[2][2]]];
    let centre = [m[3][0], m[3][1], m[3][2]];
    // The inverse of the axes, as rows: each row's dot with a world point less the centre is that point's place along the axis.
    let det = dot(axes[0], super::cross(axes[1], axes[2]));
    let inverse = if det.abs() < 1e-12 { [[0.0; 3]; 3] } else { [super::cross(axes[1], axes[2]), super::cross(axes[2], axes[0]), super::cross(axes[0], axes[1])].map(|r| r.map(|v| v / det)) };
    let mut out = [0.0; DECAL];
    for i in 0..3 {
        out[i * 4..i * 4 + 3].copy_from_slice(&axes[i]);
        out[16 + i * 4..16 + i * 4 + 3].copy_from_slice(&inverse[i]);
        out[16 + i * 4 + 3] = -dot(inverse[i], centre);
    }
    out[3] = decal.lit as u8 as f32;
    out[12..15].copy_from_slice(&centre);
    out[15] = 1.0;
    out[28..32].copy_from_slice(&decal.uv);
    out
}

/// A still model drawn once at each of `placed`, matrices whose rows act on a point.
pub(super) struct Extra<'a> {
    pub mesh: &'a MeshData,
    pub draws: Vec<Draw>,
    pub placed: &'a [Mat4],
}

/// One model of the picture as the card draws it: its buffers, sent when the card lacks them, and the copies to draw.
pub(super) struct Batch {
    pub mesh: u64,
    pub geometry: Option<Arc<Geometry>>,
    pub pose: u64,
    pub moving: Option<Arc<Vec<f32>>>,
    pub draws: Vec<Draw>,
    pub placed: Vec<Mat4>,
}

/// The same, owned, for the paint callback to carry.
pub(super) struct Scene {
    pub diagnostic: u32,
    /// The model itself first, once where it stands, then the extras.
    pub batches: Vec<Batch>,
    pub clip: [f32; 16],
    pub depth_range: [f32; 2],
    pub light_clip: [f32; 16],
    pub eye: [f32; 3],
    pub key: [f32; 3],
    pub fill: [f32; 3],
    pub up: [f32; 3],
    pub flat_light: [f32; 3],
    pub reach: f32,
    pub lit: bool,
    pub cull: bool,
    pub wireframe: bool,
    pub dark: bool,
    pub ground: Ground,
    pub effects: Option<EffectScene>,
    /// The bone matrices of this pose, when the card skins the first batch's mesh.
    pub bones: Option<Vec<Mat4>>,
    pub decals: Vec<DecalDraw>,
    pub lighting: Option<Arc<super::lighting::Lighting>>,
    /// The reference balls as `frame.wgsl`'s `probe` reads them: nought for none.
    pub probe: [f32; 4],
    /// Whether the background is the area's specular cube.
    pub sky: bool,
    /// The player's light as `frame.wgsl` reads it: where it stands and how far it reaches (nought for none), its
    /// intensity, and the model's centre for the reference balls.
    pub player: [f32; 4],
    pub player_light: [f32; 3],
    pub centre: [f32; 3],
    /// Whether the area's bloom is drawn.
    pub bloom: bool,
}

/// What the picture shows around the model, beyond the model itself.
#[derive(Clone, Copy)]
pub(super) struct Surround {
    /// The area's specular cube as the background, where the picture is lit by an area.
    pub sky: bool,
    /// The mirror and matte reference balls in the bottom left corner, where the picture is lit.
    pub probes: bool,
    /// Where the area's player light stands, where the picture is lit by an area that has one.
    pub player: Option<PlayerLight>,
    /// The area's bloom around bright light.
    pub bloom: bool,
}

impl Default for Surround {
    fn default() -> Self {
        Self { sky: false, probes: false, player: None, bloom: true }
    }
}

/// Where the player's light stands for a picture: the area's `.env` gives only its colour and intensity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PlayerLight {
    pub at: [f32; 3],
    /// How far it reaches: it fades to nothing there.
    pub reach: f32,
    /// The model's centre.
    pub centre: [f32; 3],
}

/// The reference balls' radius and their gap from the picture's edges, in points.
pub(super) const PROBE_RADIUS: f32 = 26.0;
pub(super) const PROBE_MARGIN: f32 = 14.0;

impl Scene {
    /// Shows what `look` asks for around the model in a picture of `size` points.
    pub fn surround(&mut self, look: Surround, size: egui::Vec2) {
        self.sky = look.sky && self.lit && self.lighting.is_some();
        self.bloom = look.bloom;
        self.probe = match (look.probes && self.lit, size.x > 0.0 && size.y > 0.0) {
            (true, true) => {
                let centre = egui::vec2(PROBE_MARGIN + PROBE_RADIUS, size.y - PROBE_MARGIN - PROBE_RADIUS);
                [centre.x / size.x * 2.0 - 1.0, 1.0 - centre.y / size.y * 2.0, PROBE_RADIUS / (size.y * 0.5), size.x / size.y]
            }
            _ => [0.0; 4],
        };
        let intensity = self.lighting.as_ref().map_or([0.0; 3], |l| l.env.player_light);
        match look.player.filter(|_| self.lit && intensity.iter().any(|c| *c > 0.0)) {
            Some(player) => {
                self.player = [player.at[0], player.at[1], player.at[2], player.reach];
                self.player_light = intensity;
                self.centre = player.centre;
            }
            None => self.player = [0.0; 4],
        }
    }
}

pub(super) struct Geometry {
    pub vertices: usize,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
    /// Each vertex's bones and their weights out of 255, for a skinned mesh; empty otherwise.
    pub skin: Vec<([u16; 4], [u8; 4])>,
}

/// The floor as an endless plane that each pixel's ray meets, so its horizon is a straight line.
pub(super) struct Ground {
    /// The ray through the middle of the picture, and how it turns out to the right and top edges.
    pub ray: [f32; 3],
    pub across: [f32; 3],
    pub rise: [f32; 3],
    pub axis: i32,
    pub level: f32,
    pub step: f32,
    pub line: [f32; 3],
    pub shaded: bool,
}

/// Why the graphics card cannot draw the preview, once that is known.
pub(super) fn problem(ctx: &egui::Context) -> Option<String> {
    if !super::wgpu_view::installed(ctx) {
        return Some("the window is not drawn with wgpu".to_string());
    }
    super::wgpu_view::problem(ctx)
}

/// Whether the card flies, sorts and turns particle cards itself, so the caller can send each particle's birth instead of its cards.
pub(super) fn flies(ctx: &egui::Context) -> bool {
    super::wgpu_view::flies(ctx)
}

/// Whether the card moves a skinned mesh by its bones itself, so the caller can send the bind pose and the bone matrices.
pub(super) fn skins(ctx: &egui::Context) -> bool {
    super::wgpu_view::skins(ctx)
}

/// Adds a stretch of the processor's work to the timings, when they are shown.
pub(super) fn note(ctx: &egui::Context, name: &'static str, ms: f64) {
    if super::wgpu_view::installed(ctx) {
        super::wgpu_view::note(ctx, name, ms);
    }
}

/// Turns the timings on or off, and what they are so far; `None` when the card cannot time its passes.
pub(super) fn timings(ctx: &egui::Context, on: bool) -> Option<super::wgpu_view::Timings> {
    super::wgpu_view::installed(ctx).then(|| super::wgpu_view::timings(ctx, on)).flatten()
}

/// Whether the card can time its passes.
pub(super) fn can_measure(ctx: &egui::Context) -> bool {
    super::wgpu_view::installed(ctx) && super::wgpu_view::can_measure(ctx)
}

/// Queues the picture for egui's painter; false when the graphics card cannot draw it and the caller should.
pub(super) fn draw(painter: &egui::Painter, view: View, look: Surround) -> bool {
    super::wgpu_view::installed(painter.ctx()) && super::wgpu_view::draw(painter, view, look)
}

/// One model to draw: `known` is the pose the card holds for the mesh, `None` if it has not seen the mesh:
/// its geometry is sent only then, and its moving vertices only when the pose has changed.
#[allow(clippy::too_many_arguments)]
fn batch(mesh: &MeshData, positions: &[[f32; 3]], normals: &[[f32; 3]], tangents: &[[f32; 4]], pose: u64, draws: Vec<Draw>, placed: Vec<Mat4>, known: Option<Option<u64>>) -> Batch {
    let geometry = known.is_none().then(|| {
        let uvs = mesh.uvs.iter().flatten().copied().collect();
        let skin = if mesh.skin.len() == mesh.positions.len() { mesh.skin.clone() } else { Vec::new() };
        Arc::new(Geometry { vertices: mesh.positions.len(), uvs, indices: mesh.indices.clone(), skin })
    });
    let moving = (known.flatten() != Some(pose)).then(|| {
        let mut data = Vec::with_capacity(positions.len() * MOVING);
        for ((p, n), t) in positions.iter().zip(normals).zip(tangents) {
            data.extend_from_slice(p);
            data.extend_from_slice(n);
            data.extend_from_slice(t);
        }
        Arc::new(data)
    });
    Batch { mesh: mesh.serial, geometry, pose, moving, draws, placed }
}

/// The picture to draw, owned. `known` gives the pose the card holds for a mesh by its serial, as `batch` takes it.
pub(super) fn scene(view: View, known: impl Fn(u64) -> Option<Option<u64>>) -> Scene {
    let clip = clip_matrix(view.cam, view.rect, view.target, view.radius);
    let mut batches = vec![batch(view.mesh, view.positions, view.normals, view.tangents, view.pose, view.draws, vec![IDENTITY], known(view.mesh.serial))];
    for extra in view.extras {
        let mesh = extra.mesh;
        batches.push(batch(mesh, &mesh.positions, &mesh.normals, &mesh.tangents, 0, extra.draws, seen(&clip, mesh, extra.placed), known(mesh.serial)));
    }
    let cam = view.cam;
    let (half_w, half_h) = (view.rect.width() * 0.5, view.rect.height() * 0.5);
    let pan = cam.center - view.rect.center();
    let ground = Ground {
        ray: [0, 1, 2].map(|i| cam.fwd[i] + (cam.up[i] * pan.y - cam.right[i] * pan.x) / cam.focal),
        across: cam.right.map(|axis| axis * half_w / cam.focal),
        rise: cam.up.map(|axis| axis * half_h / cam.focal),
        axis: if view.z_up { 2 } else { 1 },
        level: view.floor,
        step: view.step,
        line: [view.line.r(), view.line.g(), view.line.b()].map(|channel| channel as f32 / 255.0),
        shaded: if view.z_up { cam.eye[2] < view.floor } else { cam.eye[1] > view.floor },
    };
    Scene {
        batches,
        clip,
        depth_range: depth_range(cam, view.target, view.radius),
        light_clip: light_matrix(view.key, view.centre, view.reach),
        eye: cam.eye,
        key: view.key,
        fill: view.fill,
        up: view.up,
        diagnostic: 0,
        flat_light: view.flat_light,
        reach: view.reach,
        lit: view.lit,
        cull: view.cull,
        wireframe: view.wireframe,
        dark: view.dark,
        ground,
        effects: view.effects,
        bones: view.skinning.map(|m| m.to_vec()),
        decals: view.decals,
        lighting: view.lighting,
        probe: [0.0; 4],
        sky: false,
        player: [0.0; 4],
        player_light: [0.0; 3],
        centre: view.centre,
        bloom: true,
    }
}

/// How much further than its own size a copy may stand outside the picture and still be drawn, for the shadow it may
/// cast into it.
const CULL_MARGIN: f32 = 1.5;

/// The copies of `mesh` at `placed` whose bounding sphere the picture's `clip` takes in, at least in part: the rest would
/// only be clipped away by the card, and in a level they are most of its tiles.
pub(super) fn seen(clip: &[f32; 16], mesh: &MeshData, placed: &[Mat4]) -> Vec<Mat4> {
    let centre = [0, 1, 2].map(|k| (mesh.min[k] + mesh.max[k]) * 0.5);
    let radius = (0..3).map(|k| (mesh.max[k] - mesh.min[k]).powi(2)).sum::<f32>().sqrt() * 0.5;
    // The planes the picture lies within, from the clip matrix's rows (depth running -w to w): left, right, bottom, top, near.
    let r = |i: usize| [clip[i], clip[4 + i], clip[8 + i], clip[12 + i]];
    let (x, y, z, w) = (r(0), r(1), r(2), r(3));
    let planes = [(x, 1.0), (x, -1.0), (y, 1.0), (y, -1.0), (z, 1.0)].map(|(a, sign)| std::array::from_fn::<f32, 4, _>(|i| w[i] + a[i] * sign));
    placed
        .iter()
        .filter(|m| {
            let at = [0, 1, 2].map(|k| centre[0] * m[0][k] + centre[1] * m[1][k] + centre[2] * m[2][k] + m[3][k]);
            let scale = (0..3).map(|i| dot([m[i][0], m[i][1], m[i][2]], [m[i][0], m[i][1], m[i][2]]).sqrt()).fold(0.0, f32::max);
            let reach = radius * scale * CULL_MARGIN;
            planes.iter().all(|p| dot([p[0], p[1], p[2]], at) + p[3] >= -reach * dot([p[0], p[1], p[2]], [p[0], p[1], p[2]]).sqrt())
        })
        .copied()
        .collect()
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Rows acting on a point, laid out column by column as OpenGL reads them.
fn columns(rows: [[f32; 4]; 4]) -> [f32; 16] {
    std::array::from_fn(|i| rows[i % 4][i / 4])
}

fn row(axis: [f32; 3], scale: f32, origin: [f32; 3], shift: f32) -> [f32; 4] {
    let axis = axis.map(|a| a * scale);
    [axis[0], axis[1], axis[2], shift - dot(axis, origin)]
}

fn depth_range(cam: &Camera, centre: [f32; 3], radius: f32) -> [f32; 2] {
    let to_centre = [0, 1, 2].map(|i| centre[i] - cam.eye[i]);
    let dist = dot(to_centre, to_centre).sqrt();
    let near = (dist * 0.01).max(radius * 0.001).max(1e-4);
    let far = dist + radius * 600.0;
    [near, far]
}

/// Places points where the software picture's camera puts them, with depth spread from beside the camera out past the floor's far edge.
fn clip_matrix(cam: &Camera, rect: Rect, centre: [f32; 3], radius: f32) -> [f32; 16] {
    let (half_w, half_h) = (rect.width() * 0.5, rect.height() * 0.5);
    let pan = cam.center - rect.center();
    let [near, far] = depth_range(cam, centre, radius);
    let (a, b) = ((far + near) / (far - near), -2.0 * far * near / (far - near));
    let mix = |axis: [f32; 3], scale: f32, lean: f32| [0, 1, 2].map(|i| axis[i] * scale + cam.fwd[i] * lean);
    columns([
        row(mix(cam.right, cam.focal / half_w, pan.x / half_w), 1.0, cam.eye, 0.0),
        row(mix(cam.up, cam.focal / half_h, -pan.y / half_h), 1.0, cam.eye, 0.0),
        row(cam.fwd, a, cam.eye, b),
        row(cam.fwd, 1.0, cam.eye, 0.0),
    ])
}

/// Looks along the key light at a square around the model, nearer the light reading as less deep.
fn light_matrix(toward: [f32; 3], centre: [f32; 3], reach: f32) -> [f32; 16] {
    let hint = if toward[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let right = super::norm(super::cross(hint, toward));
    let up = super::cross(toward, right);
    let (extent, depth) = (reach * 1.6, reach * 4.0);
    columns([row(right, 1.0 / extent, centre, 0.0), row(up, 1.0 / extent, centre, 0.0), row(toward, -1.0 / depth, centre, 0.0), [0.0, 0.0, 0.0, 1.0]])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(m: &[f32; 16], p: [f32; 3]) -> [f32; 4] {
        std::array::from_fn(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
    }

    #[test]
    fn only_the_copies_the_picture_takes_in_are_drawn() {
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        let cam = Camera::orbit(&super::super::navigate::Pose::default(), true, [0.0; 3], 10.0, rect);
        let clip = clip_matrix(&cam, rect, [0.0; 3], 1.0);
        let unit = super::super::span([-0.5; 3], [0.5; 3]);
        let at = |p: [f32; 3]| [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [p[0], p[1], p[2], 1.0]];
        let side = [0, 1, 2].map(|i| cam.right[i] * 1000.0);
        let behind = [0, 1, 2].map(|i| cam.eye[i] - cam.fwd[i] * 50.0);
        let edge = [0, 1, 2].map(|i| cam.right[i] * 1.0);
        let placed = [at([0.0; 3]), at(side), at(behind), at(edge)];
        let kept = seen(&clip, &unit, &placed);
        assert_eq!(kept.len(), 2, "the middle and beside it stay, the far side and behind go");
        assert_eq!(kept[0][3][..3], [0.0; 3]);
        // A copy scaled up reaches further into the picture.
        let mut big = at([0, 1, 2].map(|i| cam.right[i] * 40.0));
        (0..3).for_each(|i| big[i][i] = 60.0);
        assert_eq!(seen(&clip, &unit, &[big]).len(), 1);
    }

    #[test]
    fn the_card_puts_points_where_the_software_camera_does() {
        let rect = Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(640.0, 480.0));
        let mut cam = Camera::orbit(&super::super::navigate::Pose::default(), true, [5.0, -3.0, -40.0], 260.0, rect);
        cam.center += egui::vec2(30.0, -12.0);
        let m = clip_matrix(&cam, rect, [5.0, -3.0, -40.0], 100.0);
        for p in [[0.0, 0.0, 0.0], [40.0, -25.0, -90.0], [-60.0, 10.0, 5.0]] {
            let (screen, depth) = cam.project(p).expect("in front of the camera");
            let c = apply(&m, p);
            let (x, y) = (c[0] / c[3], c[1] / c[3]);
            let expected = ((screen.x - rect.center().x) / (rect.width() * 0.5), -(screen.y - rect.center().y) / (rect.height() * 0.5));
            assert!((x - expected.0).abs() < 1e-4 && (y - expected.1).abs() < 1e-4, "{:?} went to {:?}, not {:?}", p, (x, y), expected);
            assert!((c[3] - depth).abs() < 1e-3);
            assert!((-1.0..1.0).contains(&(c[2] / c[3])));
        }
    }

    #[test]
    fn the_shadow_map_sees_points_nearer_the_light_as_shallower() {
        let toward = super::super::norm([0.3, -0.2, -0.9]);
        let m = light_matrix(toward, [1.0, 2.0, 3.0], 50.0);
        let near = apply(&m, [1.0 + toward[0] * 20.0, 2.0 + toward[1] * 20.0, 3.0 + toward[2] * 20.0]);
        let far = apply(&m, [1.0 - toward[0] * 20.0, 2.0 - toward[1] * 20.0, 3.0 - toward[2] * 20.0]);
        assert!(near[2] < far[2]);
        assert!(near[0].abs() < 1e-5 && near[1].abs() < 1e-5);
    }

    #[test]
    fn linear_depth_recovers_view_depth_from_clip_z() {
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(640.0, 480.0));
        let cam = Camera::orbit(&super::super::navigate::Pose::default(), true, [0.0, 0.0, 0.0], 200.0, rect);
        let m = clip_matrix(&cam, rect, [0.0, 0.0, 0.0], 100.0);
        let [near, far] = depth_range(&cam, [0.0, 0.0, 0.0], 100.0);
        for p in [[0.0, 0.0, 0.0], [30.0, -20.0, -50.0], [-40.0, 15.0, 10.0]] {
            let c = apply(&m, p);
            let d = c[2] / c[3] * 0.5 + 0.5;
            let ndc = d * 2.0 - 1.0;
            let recovered = (2.0 * near * far) / ((far + near) - ndc * (far - near));
            assert!((recovered - c[3]).abs() < 1e-2, "{:?}: recovered {}, expected {}", p, recovered, c[3]);
        }
    }
}
