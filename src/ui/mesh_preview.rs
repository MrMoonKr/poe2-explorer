//! 3D preview for `.fmt`/`.tgm`/`.smd` meshes and `.ast` skeletons, projected in
//! software into a picture with a depth test per pixel: orbit/zoom/pan camera, each shape's colour
//! texture, and a lit view from its normal and gloss maps with a shadow; optional wireframe.

use crate::parsers::model::dolm::{Dolm, IndexBuffer};
use crate::parsers::model::{ast, fmt, smd, tgm, ModelFile};
use crate::ui::material_viewer::SurfaceMap;
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

mod gpu;
pub mod lighting;
mod wgpu_view;
mod navigate;
#[path = "../../tutorials/graphics/poe.rs"]
pub(crate) mod lab;

const MAX_TRIS: usize = 300_000;
const MAX_WIRE_TRIS: usize = 60_000;

/// What each material gives the preview, by material path (`None` = the material could not be read).
pub type Materials = HashMap<String, Option<Arc<Material>>>;

/// A material as the preview draws it.
pub struct Material {
    pub colour: Option<Arc<MeshTexture>>,
    /// The map the lit picture reads surface detail from, and how its channels are packed.
    pub surface: Option<(Arc<MeshTexture>, SurfaceMap)>,
    pub glow: Option<GlowMap>,
    /// How the lit picture reads the colour and surface maps.
    pub shading: crate::ui::material_viewer::Shading,
    /// A material that only casts a shadow in the game, so its shapes are left out.
    pub hidden: bool,
}

impl Material {
    pub fn textures(&self) -> impl Iterator<Item = &Arc<MeshTexture>> {
        let glow = self.glow.as_ref();
        [self.colour.as_ref(), self.surface.as_ref().map(|(map, _)| map), glow.map(|g| &g.texture), glow.and_then(|g| g.mask.as_ref())].into_iter().flatten()
    }
}

/// What a material adds after lighting: its texture, the texture whose red masks it, and its colour times its intensity.
pub struct GlowMap {
    pub texture: Arc<MeshTexture>,
    pub mask: Option<Arc<MeshTexture>>,
    pub colour: [f32; 3],
}

/// A texture at each halving of its size, so a triangle drawn small reads texels near its own size.
pub struct MeshTexture {
    levels: Vec<Level>,
    /// Whether any texel is clear enough to cut a hole in what it covers.
    cut_out: bool,
}

struct Level {
    width: usize,
    height: usize,
    pixels: Vec<[u8; 4]>,
}

impl MeshTexture {
    pub fn new(image: &image::RgbaImage) -> Self {
        let mut levels = vec![Level { width: image.width().max(1) as usize, height: image.height().max(1) as usize, pixels: image.pixels().map(|p| p.0).collect() }];
        while let Some(smaller) = levels.last().filter(|l| l.width > 1 || l.height > 1).map(Level::halved) {
            levels.push(smaller);
        }
        Self { cut_out: image.pixels().any(|p| p.0[3] < 128), levels }
    }

    /// The same texture with its alpha kept for something other than coverage, so it cuts no holes.
    pub fn solid(mut self) -> Self {
        self.cut_out = false;
        self
    }

    pub fn bytes(&self) -> usize {
        self.levels.iter().map(|level| level.pixels.len() * 4).sum()
    }

    /// The level for a triangle that spends `share` of the texture's area on each pixel it fills.
    fn level(&self, share: f32) -> &Level {
        let full = &self.levels[0];
        let halvings = ((share * (full.width * full.height) as f32).max(1.0).log2() * 0.5).round() as usize;
        &self.levels[halvings.min(self.levels.len() - 1)]
    }
}

impl Level {
    fn halved(&self) -> Level {
        let (width, height) = ((self.width / 2).max(1), (self.height / 2).max(1));
        let at = |x: usize, y: usize| self.pixels[y.min(self.height - 1) * self.width + x.min(self.width - 1)];
        let pixels = (0..width * height)
            .map(|i| {
                let (x, y) = (i % width * 2, i / width * 2);
                let quad = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
                std::array::from_fn(|channel| (quad.iter().map(|p| p[channel] as u32).sum::<u32>() / 4) as u8)
            })
            .collect();
        Level { width, height, pixels }
    }

    /// Blends the four texels around a point, wrapping at the edges the way the game's samplers do.
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let (x, y) = (u * self.width as f32 - 0.5, v * self.height as f32 - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (across, down) = (x - left, y - top);
        let wrap = |i: f32, n: usize| (i as i64).rem_euclid(n as i64) as usize;
        let (xa, xb, ya, yb) = (wrap(left, self.width), wrap(left + 1.0, self.width), wrap(top, self.height), wrap(top + 1.0, self.height));
        let texel = |x: usize, y: usize| self.pixels[y * self.width + x];
        let (a, b, c, d) = (texel(xa, ya), texel(xb, ya), texel(xa, yb), texel(xb, yb));
        std::array::from_fn(|i| {
            let upper = a[i] as f32 + (b[i] as f32 - a[i] as f32) * across;
            let lower = c[i] as f32 + (d[i] as f32 - c[i] as f32) * across;
            upper + (lower - upper) * down
        })
    }
}

/// A colour byte as the amount of light it stands for, and that amount back as a byte.
static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| std::array::from_fn(|i| (i as f32 / 255.0).powf(2.2)));
static DISPLAY: LazyLock<[u8; 1025]> = LazyLock::new(|| std::array::from_fn(|i| ((i as f32 / 1024.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8));

const SHADOW_SIZE: usize = 1024;

/// How far toward the key light the model reaches, over a square that faces that light.
struct ShadowMap {
    right: [f32; 3],
    up: [f32; 3],
    toward: [f32; 3],
    centre: [f32; 3],
    radius: f32,
    reach: Vec<f32>,
}

impl ShadowMap {
    fn new(triangles: impl Iterator<Item = [[f32; 3]; 3]>, toward: [f32; 3], centre: [f32; 3], radius: f32) -> Self {
        let right = norm(cross(if toward[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] }, toward));
        let mut map = Self { right, up: cross(toward, right), toward, centre, radius, reach: vec![f32::NEG_INFINITY; SHADOW_SIZE * SHADOW_SIZE] };
        let edge = SHADOW_SIZE as f32 - 1.0;
        for corners in triangles {
            let [a, b, c] = corners.map(|p| map.place(p));
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            let (min_x, max_x) = (a[0].min(b[0]).min(c[0]).floor().max(0.0), a[0].max(b[0]).max(c[0]).ceil().min(edge));
            let (min_y, max_y) = (a[1].min(b[1]).min(c[1]).floor().max(0.0), a[1].max(b[1]).max(c[1]).ceil().min(edge));
            if area == 0.0 || !area.is_finite() || min_x > max_x || min_y > max_y {
                continue;
            }
            for y in min_y as usize..=max_y as usize {
                for x in min_x as usize..=max_x as usize {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let wa = ((b[0] - px) * (c[1] - py) - (b[1] - py) * (c[0] - px)) / area;
                    let wb = ((c[0] - px) * (a[1] - py) - (c[1] - py) * (a[0] - px)) / area;
                    let wc = 1.0 - wa - wb;
                    if wa >= 0.0 && wb >= 0.0 && wc >= 0.0 {
                        let cell = &mut map.reach[y * SHADOW_SIZE + x];
                        *cell = cell.max(wa * a[2] + wb * b[2] + wc * c[2]);
                    }
                }
            }
        }
        map
    }

    /// Where a point falls on the map, and how far toward the light it is.
    fn place(&self, p: [f32; 3]) -> [f32; 3] {
        let from_centre = [p[0] - self.centre[0], p[1] - self.centre[1], p[2] - self.centre[2]];
        let half = SHADOW_SIZE as f32 * 0.5;
        [half + dot(from_centre, self.right) / self.radius * half, half + dot(from_centre, self.up) / self.radius * half, dot(from_centre, self.toward)]
    }

    /// The share of the key light that reaches a point, judged over the nine cells around it for a soft edge.
    fn light(&self, p: [f32; 3]) -> f32 {
        let [x, y, height] = self.place(p);
        let clear = height + self.radius * 0.012;
        let mut open = 0;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (cx, cy) = (x as i32 + dx, y as i32 + dy);
                let outside = cx < 0 || cy < 0 || cx >= SHADOW_SIZE as i32 || cy >= SHADOW_SIZE as i32;
                open += (outside || self.reach[cy as usize * SHADOW_SIZE + cx as usize] <= clear) as u32;
            }
        }
        open as f32 / 9.0
    }
}

/// The lit picture's lights: a key light fixed to the model that casts the shadow, a fill beside the camera, and sky over ground.
struct Lights {
    key: [f32; 3],
    fill: [f32; 3],
    eye: [f32; 3],
    up: [f32; 3],
    shadow: Arc<ShadowMap>,
}

/// A triangle in picture pixels, with what the fill needs at each corner.
struct ScreenTriangle<'a> {
    points: [[f32; 2]; 3],
    inv_depth: [f32; 3],
    uv: [[f32; 2]; 3],
    /// How lit each corner is, from 0 to 1, for the picture that is not lit per pixel.
    shade: [f32; 3],
    tint: [f32; 3],
    texture: Option<&'a Level>,
    cut_out: bool,
    /// For the lit picture: where each corner is, which way it faces, and which way its texture runs across and down.
    world: [[f32; 3]; 3],
    normal: [[f32; 3]; 3],
    tangent: [[f32; 4]; 3],
    surface: Option<(&'a Level, SurfaceMap)>,
    glow: Option<(&'a Level, Option<&'a Level>, [f32; 3])>,
}

/// The ground under the model, drawn out to the horizon: a grid that fades as its squares shrink, and the model's shadow.
struct Ground {
    eye: [f32; 3],
    corner: [f32; 3],
    across: [f32; 3],
    down: [f32; 3],
    /// How far along its ray a point is for each unit of depth, which is the picture's focal length in pixels.
    reach: f32,
    /// The axis that is up, and the ground's height on it.
    axis: usize,
    level: f32,
    step: f32,
    line: Color32,
    /// False from below the ground, where the shadow would only darken the model.
    shaded: bool,
}

impl Ground {
    /// Where the ray through a pixel meets the ground, counted in grid squares, and one over its depth; `None` when it never does.
    fn meet(&self, x: f32, y: f32) -> Option<([f32; 3], [f32; 2], f32)> {
        let ray = [0, 1, 2].map(|i| self.corner[i] + self.across[i] * x + self.down[i] * y);
        let along = (self.level - self.eye[self.axis]) / ray[self.axis];
        let point = [0, 1, 2].map(|i| self.eye[i] + ray[i] * along);
        let flat = if self.axis == 2 { [point[0], point[1]] } else { [point[0], point[2]] };
        (along > 0.0 && along.is_finite()).then_some((point, flat.map(|side| side / self.step), 1.0 / (along * self.reach)))
    }

    /// The ground's colour over a pixel, alpha already multiplied in, with one over its depth.
    fn colour(&self, x: f32, y: f32, lights: Option<&Lights>) -> Option<([f32; 4], f32)> {
        let (point, square, inv_depth) = self.meet(x, y)?;
        let (right, below) = (self.meet(x + 1.0, y)?.1, self.meet(x, y + 1.0)?.1);
        let line = [0, 1].map(|side| {
            // How many squares one pixel spans here: lines a few pixels apart become the even tone they average to, so no band marks where they would shimmer.
            let span = (right[side] - square[side]).abs().max((below[side] - square[side]).abs()).max(1e-6);
            let off = (square[side] - square[side].round()).abs();
            let sharp = (1.0 - off / span).clamp(0.0, 1.0);
            sharp + (FAR_TONE - sharp) * smoothstep(0.12, 0.35, span)
        });
        // Depth is the same along a row of the picture, so the ground fades into a level horizon.
        let horizon = smoothstep(0.0, 0.05, (self.level - self.eye[self.axis]).abs() * inv_depth);
        let grid = line[0].max(line[1]) * 0.9 * horizon;
        let shadow = lights.filter(|_| self.shaded).map_or(0.0, |lights| (1.0 - lights.shadow.light(point)) * 0.41);
        let ink = [self.line.r(), self.line.g(), self.line.b()].map(|channel| channel as f32 * grid * (1.0 - shadow));
        Some(([ink[0], ink[1], ink[2], (grid + shadow - grid * shadow) * 255.0], inv_depth))
    }
}

/// The share of a pixel the grid covers where its lines are too close to draw one by one.
const FAR_TONE: f32 = 0.12;

fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Brings light above what a pixel shows down to it without washing its hue out to white.
fn keep_hue(light: [f32; 3]) -> [f32; 3] {
    let peak = light[0].max(light[1]).max(light[2]);
    if peak <= 0.8 {
        return light;
    }
    let scale = (0.8 + 0.2 * (1.0 - (-(peak - 0.8) / 0.2).exp())) / peak;
    light.map(|c| c * scale)
}

fn mix<const N: usize>(corners: [[f32; N]; 3], share: [f32; 3]) -> [f32; N] {
    std::array::from_fn(|i| corners[0][i] * share[0] + corners[1][i] * share[1] + corners[2][i] * share[2])
}

impl ScreenTriangle<'_> {
    /// Each corner's share of a point on the triangle itself, from its share on screen: nearer corners count for more.
    fn shares(&self, screen: [f32; 3]) -> [f32; 3] {
        let near = [screen[0] * self.inv_depth[0], screen[1] * self.inv_depth[1], screen[2] * self.inv_depth[2]];
        near.map(|share| share / (near[0] + near[1] + near[2]))
    }

    fn texel(&self, share: [f32; 3]) -> [f32; 4] {
        let [u, v] = mix(self.uv, share);
        self.texture.map_or([255.0; 4], |level| level.sample(u, v))
    }

    /// The light the material's glow adds over a point.
    fn glow(&self, share: [f32; 3]) -> Option<[f32; 3]> {
        let (texture, mask, colour) = self.glow?;
        let [u, v] = mix(self.uv, share);
        let texel = texture.sample(u, v);
        let masked = mask.map_or(1.0, |mask| mask.sample(u, v)[0] / 255.0);
        Some([0, 1, 2].map(|i| LINEAR[texel[i] as usize] * colour[i] * masked))
    }

    fn colour(&self, share: [f32; 3], lights: Option<&Lights>) -> Color32 {
        let texel = self.texel(share);
        let Some(lights) = lights else {
            let shade = share[0] * self.shade[0] + share[1] * self.shade[1] + share[2] * self.shade[2];
            let shown = [0, 1, 2].map(|i| texel[i] * self.tint[i] * shade);
            if let Some(glow) = self.glow(share) {
                let light = keep_hue([0, 1, 2].map(|i| (shown[i] / 255.0).max(0.0).powf(2.2) + glow[i]));
                let lit = light.map(|c| DISPLAY[(c.clamp(0.0, 1.0) * 1024.0) as usize]);
                return Color32::from_rgb(lit[0], lit[1], lit[2]);
            }
            return Color32::from_rgb(shown[0] as u8, shown[1] as u8, shown[2] as u8);
        };
        let point = mix(self.world, share);
        let facing = norm(mix(self.normal, share));
        let (mut normal, mut occlusion, mut gloss, mut shine) = (facing, 1.0, 0.3, 0.06);
        if let Some((level, packing)) = self.surface {
            let [u, v] = mix(self.uv, share);
            let map = level.sample(u, v).map(|channel| channel / 255.0);
            let (x, y) = match packing {
                SurfaceMap::NormalGlossAo => (map[0] * 2.0 - 1.0, map[1] * 2.0 - 1.0),
                SurfaceMap::NormalSpec => (map[3] * 2.0 - 1.0, map[1] * 2.0 - 1.0),
            };
            (occlusion, gloss, shine) = match packing {
                SurfaceMap::NormalGlossAo => (map[2], map[3], 0.04 + 0.5 * map[3]),
                SurfaceMap::NormalSpec => (1.0, 0.35, map[0] * 0.9),
            };
            let tangent = mix(self.tangent, share);
            let along = [0, 1, 2].map(|i| tangent[i] - facing[i] * (tangent[0] * facing[0] + tangent[1] * facing[1] + tangent[2] * facing[2]));
            if dot(along, along) > 1e-6 {
                let along = norm(along);
                let down = cross(facing, along).map(|axis| axis * tangent[3].signum());
                let out = (1.0 - x * x - y * y).max(0.0).sqrt();
                normal = norm([0, 1, 2].map(|i| along[i] * x + down[i] * y + facing[i] * out));
            }
        }
        let view = norm([lights.eye[0] - point[0], lights.eye[1] - point[1], lights.eye[2] - point[2]]);
        let direct = dot(normal, lights.key).max(0.0);
        // The lookup starts a little off the surface, or a face would shadow itself through the map's coarse cells.
        let lifted = [0, 1, 2].map(|i| point[i] + facing[i] * lights.shadow.radius * 0.01);
        let reach = if direct > 0.0 { lights.shadow.light(lifted) } else { 0.0 };
        let sky = dot(normal, lights.up) * 0.5 + 0.5;
        let spread = 1.7 * direct * reach + 0.4 * dot(normal, lights.fill).max(0.0) + (0.16 + 0.3 * sky) * occlusion;
        let half = norm([lights.key[0] + view[0], lights.key[1] + view[1], lights.key[2] + view[2]]);
        let glint = dot(normal, half).max(0.0).powf(8.0 + gloss * gloss * 240.0) * shine * (1.0 + gloss * 3.0) * reach;
        let rim = (1.0 - dot(normal, view).max(0.0)).powi(3) * 0.1 * occlusion * sky;
        let mut light = [0, 1, 2].map(|i| (LINEAR[texel[i] as usize] * self.tint[i] * spread + glint + rim).clamp(0.0, 1.0));
        if let Some(glow) = self.glow(share) {
            light = keep_hue([0, 1, 2].map(|i| light[i] + glow[i]));
        }
        let lit = light.map(|c| DISPLAY[(c.clamp(0.0, 1.0) * 1024.0) as usize]);
        Color32::from_rgb(lit[0], lit[1], lit[2])
    }
}

const BAND_ROWS: usize = 32;

/// Finds the nearest triangle over each pixel, then colours it once, with the ground laid under or over it by depth; a texel under half alpha leaves the pixel to what lies behind.
fn rasterize(width: usize, height: usize, triangles: &[ScreenTriangle], lights: Option<&Lights>, ground: Option<&Ground>) -> egui::ColorImage {
    let mut bands: Vec<Vec<u32>> = vec![Vec::new(); height.div_ceil(BAND_ROWS)];
    for (index, triangle) in triangles.iter().enumerate() {
        let ys = triangle.points.map(|p| p[1]);
        let (top, bottom) = (ys.iter().copied().fold(f32::INFINITY, f32::min), ys.iter().copied().fold(f32::NEG_INFINITY, f32::max));
        if bottom >= 0.0 && top < height as f32 {
            let (first, last) = (top.max(0.0) as usize / BAND_ROWS, (bottom as usize).min(height - 1) / BAND_ROWS);
            bands[first..=last].iter_mut().for_each(|band| band.push(index as u32));
        }
    }
    let mut pixels = vec![Color32::TRANSPARENT; width * height];
    pixels.par_chunks_mut(width * BAND_ROWS).zip(&bands).enumerate().for_each(|(band, (rows, members))| {
        let (first_row, last_row) = (band * BAND_ROWS, band * BAND_ROWS + rows.len() / width - 1);
        let mut nearest = vec![0.0_f32; rows.len()];
        let mut seen: Vec<(u32, f32, f32)> = vec![(u32::MAX, 0.0, 0.0); rows.len()];
        for &index in members {
            let triangle = &triangles[index as usize];
            let [a, b, c] = triangle.points;
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            let (min_x, max_x) = (a[0].min(b[0]).min(c[0]).floor(), a[0].max(b[0]).max(c[0]).ceil());
            let (min_y, max_y) = (a[1].min(b[1]).min(c[1]).floor().max(first_row as f32), a[1].max(b[1]).max(c[1]).ceil().min(last_row as f32));
            if area == 0.0 || !area.is_finite() || max_x < 0.0 || min_x >= width as f32 || min_y > max_y {
                continue;
            }
            for y in min_y as usize..=max_y as usize {
                let py = y as f32 + 0.5;
                for x in min_x.max(0.0) as usize..=(max_x as usize).min(width - 1) {
                    let px = x as f32 + 0.5;
                    let wa = ((b[0] - px) * (c[1] - py) - (b[1] - py) * (c[0] - px)) / area;
                    let wb = ((c[0] - px) * (a[1] - py) - (c[1] - py) * (a[0] - px)) / area;
                    let wc = 1.0 - wa - wb;
                    let at = (y - first_row) * width + x;
                    let inv_depth = wa * triangle.inv_depth[0] + wb * triangle.inv_depth[1] + wc * triangle.inv_depth[2];
                    if wa < 0.0 || wb < 0.0 || wc < 0.0 || inv_depth <= nearest[at] {
                        continue;
                    }
                    if triangle.cut_out && triangle.texel(triangle.shares([wa, wb, wc]))[3] < 127.5 {
                        continue;
                    }
                    nearest[at] = inv_depth;
                    seen[at] = (index, wa, wb);
                }
            }
        }
        for (at, (pixel, &(index, wa, wb))) in rows.iter_mut().zip(&seen).enumerate() {
            if let Some(triangle) = triangles.get(index as usize) {
                *pixel = triangle.colour(triangle.shares([wa, wb, 1.0 - wa - wb]), lights);
            }
            let over = ground.and_then(|ground| ground.colour((at % width) as f32 + 0.5, (first_row + at / width) as f32 + 0.5, lights)).filter(|(_, inv_depth)| *inv_depth > nearest[at]);
            if let Some((ink, _)) = over {
                let under = 1.0 - ink[3] / 255.0;
                *pixel = Color32::from_rgba_premultiplied((ink[0] + pixel.r() as f32 * under) as u8, (ink[1] + pixel.g() as f32 * under) as u8, (ink[2] + pixel.b() as f32 * under) as u8, (ink[3] + pixel.a() as f32 * under) as u8);
            }
        }
    });
    egui::ColorImage::new([width, height], pixels)
}

pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    /// One per position; zero where the file gives the vertex none.
    pub uvs: Vec<[f32; 2]>,
    /// One per position, unit length; zero where the file gives the vertex none.
    pub normals: Vec<[f32; 3]>,
    /// One per position: the way the texture runs across, then the sign that turns normal x tangent to run down it; zero where the file gives none.
    pub tangents: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    /// Bone segments for skeletons.
    pub lines: Vec<(usize, usize)>,
    /// `(name, first triangle, triangle count)`.
    pub shapes: Vec<(String, usize, usize)>,
    /// The `.mat` each shape is drawn with, as a key into `Materials`, where the file names one.
    pub materials: Vec<Option<String>>,
    /// One per position for a mesh bound to bones: up to four bone indices and their weights out of 255; empty otherwise.
    pub skin: Vec<([u16; 4], [u8; 4])>,
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Unique to this geometry, so a copy kept on the graphics card can be found again.
    serial: u64,
}

/// A skinned mesh's vertices once its bones have moved.
pub struct Posed {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tangents: Vec<[f32; 4]>,
}

/// What a room adds around the meshes it places: its decals and its light.
#[derive(Default)]
pub struct Room<'a> {
    pub decals: &'a [Decal],
    pub lighting: Option<&'a Arc<lighting::Lighting>>,
}

/// A picture laid on whatever lies inside a box: the box as rows acting on a point of the unit cube (its third axis the one
/// it is pressed along), the piece of the material's colour texture it shows, and how it blends.
#[derive(Debug, Clone, PartialEq)]
pub struct Decal {
    pub material: String,
    pub to_world: crate::parsers::model::pose::Mat4,
    /// Left, top, right and bottom, as fractions of the texture.
    pub uv: [f32; 4],
    /// Multiplies what is below rather than covering it.
    pub multiply: bool,
    /// Takes the scene's light, as the ground below it does.
    pub lit: bool,
}

/// Asks for a material or texture the view shows, whether it is decoded or not: what a view stops asking for may be let go.
fn ask(wanted: &mut Vec<String>, name: &str) {
    if wanted.last().is_none_or(|last| last != name) {
        wanted.push(name.to_string());
    }
}

/// The card's runs of decals, one a material and blend, `gpu::DECAL` floats a decal.
fn decal_draws(decals: &[Decal], textured: bool, materials: &Materials, wanted: &mut Vec<String>) -> Vec<gpu::DecalDraw> {
    let mut draws: Vec<gpu::DecalDraw> = Vec::new();
    for decal in decals {
        if !textured {
            continue;
        }
        ask(wanted, &decal.material);
        let Some(material) = materials.get(&decal.material).cloned().flatten() else { continue };
        let at = match draws.iter().position(|d| Arc::ptr_eq(&d.material, &material) && d.multiply == decal.multiply) {
            Some(at) => at,
            None => {
                draws.push(gpu::DecalDraw { material, multiply: decal.multiply, instances: Vec::new() });
                draws.len() - 1
            }
        };
        draws[at].instances.extend(gpu::decal_instance(decal));
    }
    draws
}

/// A still model the preview draws at each of its places, matrices whose rows act on a point.
pub struct Placed<'a> {
    pub mesh: &'a MeshData,
    pub at: &'a [crate::parsers::model::pose::Mat4],
}

/// The card's draws of every shape of a model drawn beside the one shown, asking for their materials.
fn extra_draws(mesh: &MeshData, textured: bool, lit: bool, dark: bool, materials: &Materials, wanted: &mut Vec<String>) -> Vec<gpu::Draw> {
    let material = |i: usize, wanted: &mut Vec<String>| {
        let name = mesh.materials.get(i)?.as_ref().filter(|_| textured)?;
        ask(wanted, name);
        materials.get(name).cloned().flatten()
    };
    if mesh.shapes.is_empty() {
        let (tint, darkest) = surface_tint(false, lit, shape_color(0, dark));
        return vec![gpu::Draw { first: 0, count: mesh.indices.len(), material: None, tint, darkest, hidden: false }];
    }
    (0..mesh.shapes.len())
        .map(|i| {
            let (_, start, count) = &mesh.shapes[i];
            let material = material(i, wanted);
            let (tint, darkest) = surface_tint(material.as_ref().is_some_and(|m| m.colour.is_some()), lit, shape_color(i, dark));
            gpu::Draw { first: start * 3, count: count * 3, hidden: material.as_ref().is_some_and(|m| m.hidden), material, tint, darkest }
        })
        .collect()
}

/// A skinned mesh's pose: a matrix per bone, and the vertices it gives, worked out on the processor only when something asks
/// (picking, the software picture, framing), since the graphics card moves the vertices itself.
pub struct Pose {
    pub skinning: Vec<crate::parsers::model::pose::Mat4>,
    posed: std::sync::OnceLock<Posed>,
}

impl Pose {
    pub fn new(skinning: Vec<crate::parsers::model::pose::Mat4>) -> Self {
        Self { skinning, posed: std::sync::OnceLock::new() }
    }

    /// The mesh's vertices in this pose.
    pub fn vertices(&self, mesh: &MeshData) -> &Posed {
        self.posed.get_or_init(|| mesh.posed(&self.skinning))
    }
}

/// A mesh's positions, normals and tangents, in `pose` when it is skinned and has one.
fn vertices<'a>(mesh: &'a MeshData, pose: Option<&'a Pose>) -> (&'a [[f32; 3]], &'a [[f32; 3]], &'a [[f32; 4]]) {
    match pose.filter(|_| mesh.is_skinned()) {
        Some(pose) => {
            let posed = pose.vertices(mesh);
            (&posed.positions, &posed.normals, &posed.tangents)
        }
        None => (&mesh.positions, &mesh.normals, &mesh.tangents),
    }
}

/// What moves a mesh in the preview: its pose, the bones as joints and links, and a number that changes with the pose.
pub struct Motion<'a> {
    pub pose: Option<&'a Pose>,
    pub joints: &'a [[f32; 3]],
    pub links: &'a [(usize, usize)],
    pub version: u64,
    pub effects: Option<crate::ui::effects::Shown<'a>>,
    pub bounds: Option<([f32; 3], [f32; 3])>,
}

impl MeshData {
    fn finish(mut self) -> Self {
        let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for p in &self.positions {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        if self.positions.is_empty() {
            min = [0.0; 3];
            max = [0.0; 3];
        }
        self.min = min;
        self.max = max;
        self.uvs.resize(self.positions.len(), [0.0, 0.0]);
        self.normals.resize(self.positions.len(), [0.0; 3]);
        self.tangents.resize(self.positions.len(), [0.0; 4]);
        if !self.skin.is_empty() {
            self.skin.resize(self.positions.len(), ([0; 4], [255, 0, 0, 0]));
        }
        self.materials.resize(self.shapes.len(), None);
        self.serial = next_serial();
        self
    }

    pub fn is_skinned(&self) -> bool {
        !self.skin.is_empty()
    }

    /// The highest bone a vertex names, for a check against the skeleton it is drawn with.
    pub fn highest_bone(&self) -> Option<u16> {
        self.skin.iter().flat_map(|(bones, weights)| bones.iter().zip(weights).filter(|(_, w)| **w > 0).map(|(b, _)| *b)).max()
    }

    /// Moves the mesh onto bones from `first` on, where it is bound to bones, and wholly onto `socket` where it is not.
    pub fn ride(&mut self, first: usize, socket: usize) {
        if self.is_skinned() {
            self.skin.iter_mut().for_each(|(bones, _)| *bones = bones.map(|b| b + first as u16));
        } else {
            self.skin = vec![([socket as u16, 0, 0, 0], [255, 0, 0, 0]); self.positions.len()];
        }
    }

    /// Adds another mesh's vertices, triangles and shapes after these; a mesh with no bones of its own rides on bone 0.
    pub fn append(&mut self, other: MeshData) {
        let (base, first) = (self.positions.len() as u32, self.triangle_count());
        if self.is_skinned() || other.is_skinned() {
            self.skin.resize(self.positions.len(), ([0; 4], [255, 0, 0, 0]));
            match other.is_skinned() {
                true => self.skin.extend(other.skin),
                false => self.skin.extend(std::iter::repeat_n(([0; 4], [255, 0, 0, 0]), other.positions.len())),
            }
        }
        self.positions.extend(other.positions);
        self.uvs.extend(other.uvs);
        self.normals.extend(other.normals);
        self.tangents.extend(other.tangents);
        self.indices.extend(other.indices.into_iter().map(|i| i + base));
        self.shapes.extend(other.shapes.into_iter().map(|(name, start, count)| (name, start + first, count)));
        self.materials.extend(other.materials);
        let whole = std::mem::replace(self, empty());
        *self = whole.finish();
    }

    /// Drops the triangles of every shape named in `names`, ignoring case; returns how many shapes went.
    pub fn hide_shapes(&mut self, names: &[String]) -> usize {
        let hidden: Vec<usize> = self.shapes.iter().enumerate().filter(|(_, (name, _, _))| names.iter().any(|n| n.eq_ignore_ascii_case(name))).map(|(i, _)| i).collect();
        if hidden.is_empty() {
            return 0;
        }
        let mut indices = Vec::with_capacity(self.indices.len());
        let mut shapes = Vec::with_capacity(self.shapes.len() - hidden.len());
        let mut materials = Vec::with_capacity(shapes.capacity());
        for (i, (name, start, count)) in self.shapes.iter().enumerate() {
            if hidden.contains(&i) {
                continue;
            }
            shapes.push((name.clone(), indices.len() / 3, *count));
            indices.extend_from_slice(&self.indices[start * 3..(start + count) * 3]);
            materials.push(self.materials.get(i).cloned().flatten());
        }
        (self.indices, self.shapes, self.materials) = (indices, shapes, materials);
        self.serial = next_serial();
        hidden.len()
    }

    /// The vertices carried by `skinning`, one matrix per bone; an unskinned mesh comes back as it is.
    pub fn posed(&self, skinning: &[crate::parsers::model::pose::Mat4]) -> Posed {
        use crate::parsers::model::pose::{apply, turn};
        if !self.is_skinned() || skinning.is_empty() {
            return Posed { positions: self.positions.clone(), normals: self.normals.clone(), tangents: self.tangents.clone() };
        }
        let blend = |i: usize| -> [[f32; 4]; 4] {
            let (bones, weights) = self.skin[i];
            let total = weights.iter().map(|w| *w as f32).sum::<f32>();
            if total <= 0.0 {
                return skinning[0];
            }
            let mut m = [[0.0; 4]; 4];
            for (bone, weight) in bones.iter().zip(weights).filter(|(_, w)| *w > 0) {
                let share = weight as f32 / total;
                let bone = skinning.get(*bone as usize).unwrap_or(&skinning[0]);
                for (row, from) in m.iter_mut().zip(bone) {
                    for (cell, value) in row.iter_mut().zip(from) {
                        *cell += value * share;
                    }
                }
            }
            m
        };
        let move_one = |i: usize| {
            let m = blend(i);
            let normal = if self.normals[i] == [0.0; 3] { [0.0; 3] } else { norm(turn(&m, self.normals[i])) };
            let t = self.tangents[i];
            let tangent = if t[3] == 0.0 {
                [0.0; 4]
            } else {
                let [x, y, z] = norm(turn(&m, [t[0], t[1], t[2]]));
                [x, y, z, t[3]]
            };
            (apply(&m, self.positions[i]), normal, tangent)
        };
        // This runs every frame an animation plays; waking the whole thread pool for a small mesh costs more than it saves.
        let moved: Vec<([f32; 3], [f32; 3], [f32; 4])> = if self.positions.len() > 60_000 {
            (0..self.positions.len()).into_par_iter().map(move_one).collect()
        } else {
            (0..self.positions.len()).map(move_one).collect()
        };
        let mut posed = Posed { positions: Vec::with_capacity(moved.len()), normals: Vec::with_capacity(moved.len()), tangents: Vec::with_capacity(moved.len()) };
        for (p, n, t) in moved {
            posed.positions.push(p);
            posed.normals.push(n);
            posed.tangents.push(t);
        }
        posed
    }

    /// The mesh fixed in the pose `skinning` gives it, no longer bound to bones; an unskinned mesh stays as it is.
    pub fn frozen(mut self, skinning: &[crate::parsers::model::pose::Mat4]) -> Self {
        if !self.is_skinned() || skinning.is_empty() {
            return self;
        }
        let posed = self.posed(skinning);
        (self.positions, self.normals, self.tangents) = (posed.positions, posed.normals, posed.tangents);
        self.skin.clear();
        self.finish()
    }

    /// Gives each run of shapes its material, in the order a `.sm` lists them.
    pub fn set_materials<'a>(&mut self, runs: impl Iterator<Item = (Option<&'a str>, usize)>) {
        self.materials = runs.flat_map(|(material, shapes)| std::iter::repeat_n(material.and_then(material_key), shapes)).collect();
        self.materials.resize(self.shapes.len(), None);
    }

    /// Bones alone: a joint per bone and a line from each to its parent.
    pub fn bones(joints: Vec<[f32; 3]>, lines: Vec<(usize, usize)>) -> Self {
        MeshData { positions: joints, lines, ..empty() }.finish()
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

fn indices_of(buf: &IndexBuffer) -> Vec<u32> {
    match buf {
        IndexBuffer::U16(v) => v.iter().map(|i| *i as u32).collect(),
        IndexBuffer::U32(v) => v.clone(),
    }
}

impl From<crate::ui::world::mesh_preview::MeshData> for MeshData {
    fn from(m: crate::ui::world::mesh_preview::MeshData) -> Self {
        Self {
            positions: m.positions,
            uvs: m.uvs,
            normals: m.normals,
            tangents: m.tangents,
            indices: m.indices,
            lines: m.lines,
            shapes: m.shapes,
            materials: m.materials,
            skin: m.skin,
            min: m.min,
            max: m.max,
            serial: next_serial(),
        }
    }
}

fn next_serial() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn empty() -> MeshData {
    MeshData { positions: Vec::new(), uvs: Vec::new(), normals: Vec::new(), tangents: Vec::new(), indices: Vec::new(), lines: Vec::new(), shapes: Vec::new(), materials: Vec::new(), skin: Vec::new(), min: [0.0; 3], max: [0.0; 3], serial: 0 }
}

/// A mesh that draws nothing and only spans the box from `min` to `max`, for the preview to frame what is drawn beside it.
pub fn span(min: [f32; 3], max: [f32; 3]) -> MeshData {
    let mut out = empty();
    out.positions = vec![min, max];
    // Two triangles shrunk to a point each, so the preview has triangles to draw and draws none.
    out.indices = vec![0, 0, 0, 1, 1, 1];
    out.finish()
}

/// A copy of `mesh` with each point moved along z by `lift` of where it is.
pub fn lifted(mesh: &MeshData, lift: impl Fn([f32; 3]) -> f32) -> MeshData {
    MeshData {
        positions: mesh.positions.iter().map(|&p| [p[0], p[1], p[2] + lift(p)]).collect(),
        uvs: mesh.uvs.clone(),
        normals: mesh.normals.clone(),
        tangents: mesh.tangents.clone(),
        indices: mesh.indices.clone(),
        lines: mesh.lines.clone(),
        shapes: mesh.shapes.clone(),
        materials: mesh.materials.clone(),
        skin: mesh.skin.clone(),
        min: mesh.min,
        max: mesh.max,
        serial: 0,
    }
    .finish()
}

/// A turn in the ground plane, rows first, which may mirror.
pub type Turn = [[f32; 2]; 2];

/// A turn in the ground plane that leaves a mesh as it is.
pub const UNTURNED: Turn = [[1.0, 0.0], [0.0, 1.0]];

/// A shape's name and the material it is drawn with.
type ShapeKey = (String, Option<String>);

/// Copies of meshes without bones, each turned in the ground plane by its matrix (which may mirror) and moved by its offset, joined into one with a shape for each name and material their shapes share.
pub fn assemble(parts: &[(&MeshData, Turn, [f32; 3])]) -> MeshData {
    let mut out = empty();
    let mut groups: Vec<(ShapeKey, Vec<u32>)> = Vec::new();
    let mut group_of: HashMap<ShapeKey, usize> = HashMap::new();
    for (mesh, m, offset) in parts {
        let base = out.positions.len() as u32;
        let turn = |x: f32, y: f32| [m[0][0] * x + m[0][1] * y, m[1][0] * x + m[1][1] * y];
        let mirrored = m[0][0] * m[1][1] - m[0][1] * m[1][0] < 0.0;
        out.positions.extend(mesh.positions.iter().map(|p| {
            let [x, y] = turn(p[0], p[1]);
            [x + offset[0], y + offset[1], p[2] + offset[2]]
        }));
        out.uvs.extend_from_slice(&mesh.uvs);
        out.normals.extend(mesh.normals.iter().map(|n| {
            let [x, y] = turn(n[0], n[1]);
            [x, y, n[2]]
        }));
        // A mirror flips which way normal x tangent runs.
        out.tangents.extend(mesh.tangents.iter().map(|t| {
            let [x, y] = turn(t[0], t[1]);
            [x, y, t[2], if mirrored { -t[3] } else { t[3] }]
        }));
        let whole = [(String::new(), 0, mesh.triangle_count())];
        let shapes = if mesh.shapes.is_empty() { &whole[..] } else { &mesh.shapes[..] };
        for (i, (name, start, count)) in shapes.iter().enumerate() {
            let key = (name.clone(), mesh.materials.get(i).cloned().flatten());
            let group = *group_of.entry(key.clone()).or_insert_with(|| {
                groups.push((key, Vec::new()));
                groups.len() - 1
            });
            for [a, b, c] in mesh.indices[start * 3..(start + count) * 3].as_chunks::<3>().0 {
                let [a, b, c] = [a + base, b + base, c + base];
                groups[group].1.extend(if mirrored { [a, c, b] } else { [a, b, c] });
            }
        }
    }
    for ((name, material), indices) in groups.into_iter().filter(|(_, indices)| !indices.is_empty()) {
        out.shapes.push((name, out.indices.len() / 3, indices.len() / 3));
        out.materials.push(material);
        out.indices.extend(indices);
    }
    out.finish()
}

/// The key a material's texture is cached under, for a path that names a `.mat`.
pub fn material_key(path: &str) -> Option<String> {
    let key = crate::ui::links::normalize(path).to_ascii_lowercase();
    key.ends_with(".mat").then_some(key)
}

/// How a mesh keeps each axis of its normals and tangents in a byte.
#[derive(Clone, Copy)]
enum AxisBytes {
    /// FMT v8, TGM v8 and SMD v2: a byte around 127.5.
    Unsigned,
    /// Every DOLm mesh: a signed byte.
    Signed,
}

impl AxisBytes {
    fn axis(self, byte: u8) -> f32 {
        match self {
            AxisBytes::Unsigned => (byte as f32 - 127.5) / 127.5,
            AxisBytes::Signed => byte as i8 as f32 / 127.0,
        }
    }
}

/// A direction as the files store one; zero when the bytes are not a direction.
fn direction(bytes: [u8; 3], packing: AxisBytes) -> [f32; 3] {
    let v = bytes.map(|byte| packing.axis(byte));
    if dot(v, v) > 0.25 { norm(v) } else { [0.0; 3] }
}

/// A tangent with its fourth axis, which is positive when normal x tangent runs up the texture, not down it.
fn tangent(bytes: [u8; 4], packing: AxisBytes) -> [f32; 4] {
    let [x, y, z] = direction([bytes[0], bytes[1], bytes[2]], packing);
    if [x, y, z] == [0.0; 3] { [0.0; 4] } else { [x, y, z, if packing.axis(bytes[3]) > 0.0 { -1.0 } else { 1.0 }] }
}

fn push_vertices(out: &mut MeshData, vertices: &[crate::parsers::model::dolm::Vertex], packing: AxisBytes) {
    out.uvs.resize(out.positions.len(), [0.0, 0.0]);
    out.normals.resize(out.positions.len(), [0.0; 3]);
    out.tangents.resize(out.positions.len(), [0.0; 4]);
    out.positions.extend(vertices.iter().map(|v| v.pos));
    out.uvs.extend(vertices.iter().map(|v| v.tex_coord0.unwrap_or([0.0, 0.0])));
    out.normals.extend(vertices.iter().map(|v| direction([v.normal[0] as u8, v.normal[1] as u8, v.normal[2] as u8], packing)));
    out.tangents.extend(vertices.iter().map(|v| tangent(v.tangent.map(|byte| byte as u8), packing)));
    if vertices.iter().any(|v| v.skin_bones.is_some()) {
        out.skin.resize(out.positions.len() - vertices.len(), ([0; 4], [255, 0, 0, 0]));
        out.skin.extend(vertices.iter().map(|v| (v.skin_bones.unwrap_or([0; 4]).map(u16::from), v.skin_weights.unwrap_or([255, 0, 0, 0]))));
    }
}

/// Adds the most detailed LOD and returns its shapes as `(first triangle, triangle count)`.
fn append_dolm(out: &mut MeshData, dolm: &Dolm) -> Vec<(usize, usize)> {
    let Some(lod) = dolm.lods.iter().max_by_key(|l| l.indices.len()) else { return Vec::new() };
    let base = out.positions.len() as u32;
    let first = out.indices.len() / 3;
    push_vertices(out, &lod.vertices, AxisBytes::Signed);
    out.indices.extend(indices_of(&lod.indices).into_iter().map(|i| i + base));
    let total = out.indices.len() / 3 - first;
    lod.shape_extents
        .iter()
        .map(|ext| {
            let start = (ext.start_index as usize / 3).min(total);
            (first + start, (ext.count_index as usize / 3).min(total - start))
        })
        .collect()
}

/// Adds a version 15 cell's share of a mesh, moved from the cell's frame into the tile's.
fn append_cell_part(out: &mut MeshData, lod: &crate::parsers::model::dolm::Mesh, all: &[u32], part: &tgm::CellPart, [x, y]: [f32; 2]) {
    let start = part.first_index as usize;
    let Some(range) = all.get(start..start + part.indices as usize) else { return };
    let (Some(&lo), Some(&hi)) = (range.iter().min(), range.iter().max()) else { return };
    let Some(vertices) = lod.vertices.get(lo as usize..=hi as usize) else { return };
    let base = out.positions.len();
    push_vertices(out, vertices, AxisBytes::Signed);
    for p in &mut out.positions[base..] {
        p[0] += x;
        p[1] += y;
    }
    out.indices.extend(range.iter().map(|i| i - lo + base as u32));
}

/// Triangle ranges for shapes that record only where each one starts.
fn ranges_from_starts(starts: impl Iterator<Item = usize>, total: usize) -> Vec<(usize, usize)> {
    let starts: Vec<usize> = starts.map(|s| s.min(total)).collect();
    starts
        .iter()
        .enumerate()
        .map(|(i, &start)| (start, starts.get(i + 1).copied().unwrap_or(total).clamp(start, total) - start))
        .collect()
}

/// A tile's geometry with each shape of its main mesh in the material `main` names for it, by the cell it lies in (row by
/// row from the south-west, east first; `cell` for a file that holds one cell) and its place among that cell's shapes,
/// and its ground in `ground`.
pub fn extract_tile(tile: &tgm::TgmFile, cell: usize, main: &dyn Fn(usize, usize) -> Option<String>, ground: Option<&str>) -> Option<MeshData> {
    let mut out = empty();
    let key = |m: Option<String>| m.as_deref().and_then(material_key);
    let mut grounds = Vec::new();
    match &tile.section {
        tgm::Section::V8(s) => {
            for (mi, m) in s.meshes.iter().enumerate() {
                let base = out.positions.len() as u32;
                let first = out.indices.len() / 3;
                push_vertices(&mut out, &m.vertices, AxisBytes::Unsigned);
                out.indices.extend(indices_of(&m.indices).into_iter().map(|i| i + base));
                let total = out.indices.len() / 3 - first;
                if mi == 0 {
                    for (k, e) in m.shape_extents.iter().enumerate() {
                        let start = (e.index_base as usize / 3).min(total);
                        out.shapes.push(("main".into(), first + start, (e.index_count as usize / 3).min(total - start)));
                        out.materials.push(key(main(cell, k)));
                    }
                } else {
                    grounds.push((first, total));
                }
            }
        }
        tgm::Section::V9(s) => {
            for (gi, g) in s.geometries.iter().enumerate() {
                let first = out.indices.len() / 3;
                let shapes = append_dolm(&mut out, &g.dolm);
                if gi == 0 {
                    for (k, (start, count)) in shapes.into_iter().enumerate() {
                        out.shapes.push(("main".into(), start, count));
                        out.materials.push(key(main(cell, k)));
                    }
                } else {
                    grounds.push((first, out.indices.len() / 3 - first));
                }
            }
        }
        tgm::Section::V15(s) => {
            let indices: Vec<Vec<u32>> = s.meshes.iter().map(|(_, m)| m.lods.first().map(|l| indices_of(&l.indices)).unwrap_or_default()).collect();
            let width = s.size[0].max(1) as usize;
            for (i, c) in s.cells.iter().enumerate() {
                let Some(c) = c else { continue };
                let at = [(i % width) as f32 * TILE_UNITS, (i / width) as f32 * TILE_UNITS];
                for (part, is_ground) in [(&c.main, false), (&c.ground, true)] {
                    let Some(part) = part else { continue };
                    let Some(lod) = s.meshes.get(part.mesh as usize).and_then(|(_, m)| m.lods.first()) else { continue };
                    let first = out.indices.len() / 3;
                    append_cell_part(&mut out, lod, &indices[part.mesh as usize], part, at);
                    let total = out.indices.len() / 3 - first;
                    if is_ground {
                        grounds.push((first, total));
                        continue;
                    }
                    // A shape's first index counts from the part's own, or from the mesh's when the first shape starts there.
                    let from = if part.shapes.first().is_some_and(|sh| sh.first_index >= part.first_index && part.first_index > 0) { part.first_index } else { 0 };
                    for (k, sh) in part.shapes.iter().enumerate() {
                        let start = ((sh.first_index.saturating_sub(from)) as usize / 3).min(total);
                        out.shapes.push(("main".into(), first + start, (sh.indices as usize / 3).min(total - start)));
                        out.materials.push(key(main(i, k)));
                    }
                }
            }
        }
    }
    // The ground runs as one shape, after the main mesh, which may have left triangles to no shape: those stay unshaded by any material.
    if !grounds.is_empty() {
        let ground_key = ground.and_then(material_key);
        for (first, count) in grounds {
            out.shapes.push(("ground".into(), first, count));
            out.materials.push(ground_key.clone());
        }
    }
    (!out.positions.is_empty()).then(|| out.finish())
}

/// World units across one tile.
const TILE_UNITS: f32 = crate::parsers::arm::WORLD_UNITS_PER_TILE;

/// Geometry the preview can draw, or `None` when the file has no vertices.
pub fn extract(model: &ModelFile) -> Option<MeshData> {
    let mut out = empty();
    match model {
        ModelFile::Fmt(f) => {
            // v9 shapes carry no triangle start; their ranges are the DOLm LOD's shape extents.
            let ranges = match &f.section {
                fmt::Section::V8(s) => {
                    out.positions.extend(s.vertex_buffer.iter().map(|v| v.pos));
                    out.uvs.extend(s.vertex_buffer.iter().map(|v| v.uv));
                    out.normals.extend(s.vertex_buffer.iter().map(|v| direction([v.unk[0], v.unk[1], v.unk[2]], AxisBytes::Unsigned)));
                    out.tangents.extend(s.vertex_buffer.iter().map(|v| tangent([v.unk[4], v.unk[5], v.unk[6], v.unk[7]], AxisBytes::Unsigned)));
                    out.indices = indices_of(&s.index_buffer);
                    ranges_from_starts(f.shapes.iter().map(|s| s.triangle_start as usize), out.indices.len() / 3)
                }
                fmt::Section::V9(d) => append_dolm(&mut out, d),
            };
            for (s, (start, count)) in f.shapes.iter().zip(ranges) {
                out.shapes.push((if s.name.is_empty() { s.material.clone() } else { s.name.clone() }, start, count));
                out.materials.push(material_key(&s.material));
            }
        }
        ModelFile::Tgm(t) => match &t.section {
            tgm::Section::V8(s) => {
                for (mi, m) in s.meshes.iter().enumerate() {
                    let base = out.positions.len() as u32;
                    let first = out.indices.len() / 3;
                    push_vertices(&mut out, &m.vertices, AxisBytes::Unsigned);
                    out.indices.extend(indices_of(&m.indices).into_iter().map(|i| i + base));
                    out.shapes.push((if mi == 0 { "main".into() } else { "ground".into() }, first, out.indices.len() / 3 - first));
                }
            }
            tgm::Section::V9(s) => {
                for (gi, g) in s.geometries.iter().enumerate() {
                    let first = out.indices.len() / 3;
                    append_dolm(&mut out, &g.dolm);
                    out.shapes.push((if gi == 0 { "main".into() } else { "ground".into() }, first, out.indices.len() / 3 - first));
                }
            }
            tgm::Section::V15(s) => {
                let indices: Vec<Vec<u32>> = s.meshes.iter().map(|(_, m)| m.lods.first().map(|l| indices_of(&l.indices)).unwrap_or_default()).collect();
                for (name, ground) in [("main", false), ("ground", true)] {
                    let first = out.indices.len() / 3;
                    for (cell, at) in s.placed_cells() {
                        let Some(part) = (if ground { &cell.ground } else { &cell.main }) else { continue };
                        if let Some(lod) = s.meshes[part.mesh as usize].1.lods.first() {
                            append_cell_part(&mut out, lod, &indices[part.mesh as usize], part, at);
                        }
                    }
                    out.shapes.push((name.into(), first, out.indices.len() / 3 - first));
                }
            }
        },
        ModelFile::Smd(s) => match &s.section {
            smd::Section::V2(v2) => {
                push_vertices(&mut out, &v2.vertex_buffer, AxisBytes::Unsigned);
                out.indices = indices_of(&v2.index_buffer);
                let ranges = ranges_from_starts(v2.shape_extents.iter().map(|s| s.triangle_index as usize), out.indices.len() / 3);
                for (s, (start, count)) in v2.shape_extents.iter().zip(ranges) {
                    out.shapes.push((s.name.clone(), start, count));
                }
            }
            smd::Section::V3(v3) => {
                for (i, (start, count)) in append_dolm(&mut out, &v3.dolm).into_iter().enumerate() {
                    let name = v3.shape_names.get(i).cloned().unwrap_or_else(|| format!("shape {}", i));
                    out.shapes.push((name, start, count));
                }
            }
        },
        ModelFile::Ast(a) => {
            let bones: &[ast::Bone] = &a.bones;
            let n = bones.len();
            let mut parent = vec![None; n];
            for (i, b) in bones.iter().enumerate() {
                let mut c = b.child.map(|c| c as usize);
                while let Some(ci) = c {
                    if ci < n && parent[ci].is_none() && ci != i {
                        parent[ci] = Some(i);
                        c = bones[ci].sibling.map(|s| s as usize);
                    } else {
                        break;
                    }
                }
            }
            // Row-major transforms with the translation in the last row; local to parent.
            let mut world: Vec<Option<[[f32; 4]; 4]>> = vec![None; n];
            fn resolve(i: usize, bones: &[ast::Bone], parent: &[Option<usize>], world: &mut Vec<Option<[[f32; 4]; 4]>>, depth: usize) -> [[f32; 4]; 4] {
                if let Some(w) = world[i] {
                    return w;
                }
                let local = bones[i].transform;
                let w = match parent[i] {
                    Some(p) if depth < 64 => mul(&local, &resolve(p, bones, parent, world, depth + 1)),
                    _ => local,
                };
                world[i] = Some(w);
                w
            }
            for i in 0..n {
                let w = resolve(i, bones, &parent, &mut world, 0);
                out.positions.push([w[3][0], w[3][1], w[3][2]]);
            }
            for (i, p) in parent.iter().enumerate() {
                if let Some(p) = p {
                    out.lines.push((*p, i));
                }
            }
        }
    }
    if out.positions.is_empty() {
        return None;
    }
    Some(out.finish())
}

fn mul(a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut r = [[0.0; 4]; 4];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

pub struct MeshPreviewState {
    pose: navigate::Pose,
    /// Where Reset view returns to.
    home: navigate::Pose,
    /// The view a key or a click asked for, which the camera glides to.
    goal: Option<navigate::Pose>,
    pub wireframe: bool,
    pub cull: bool,
    pub z_up: bool,
    pub textured: bool,
    pub lit: bool,
    /// Light from the area's `.env` when one is given, rather than the preview's own lights.
    pub env: bool,
    /// Show the area's specular cube behind the model while it lights it.
    pub sky: bool,
    /// Show the mirror and matte reference balls and what lights the picture, while it is lit.
    pub probes: bool,
    /// Light with the area's player light too, standing in front of the model, when the area has one.
    pub player: bool,
    /// The area's bloom: the glow it spreads around bright light.
    pub bloom: bool,
    /// The key light's yaw and pitch, around the model like the camera's.
    light: [f32; 2],
    pub shape: Option<usize>,
    pub bones: bool,
    /// Draw with the graphics card when it can, rather than in software.
    pub gpu: bool,
    /// Show how long each stretch of the picture's work takes, over the picture.
    pub timings: bool,
    /// The last picture drawn and the hash of everything it was drawn from.
    picture: Option<(u64, egui::TextureHandle)>,
    shadow: Option<(u64, Arc<ShadowMap>)>,
    /// Whether it has taken the settings the last view was left with.
    shared: bool,
}

/// The toggles of a view, and the way its light turns, which a view takes from the one before it: they stay as they were
/// left when another model is shown, and are kept in the `[view]` section of `config.ini` beside the program for the next
/// time it runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewSettings {
    wireframe: bool,
    cull: bool,
    z_up: bool,
    textured: bool,
    lit: bool,
    env: bool,
    sky: bool,
    probes: bool,
    player: bool,
    bloom: bool,
    light: [f32; 2],
    bones: bool,
    gpu: bool,
    timings: bool,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self::of(&MeshPreviewState::default())
    }
}

impl ViewSettings {
    fn of(s: &MeshPreviewState) -> Self {
        let MeshPreviewState { wireframe, cull, z_up, textured, lit, env, sky, probes, player, bloom, light, bones, gpu, timings, .. } = *s;
        Self { wireframe, cull, z_up, textured, lit, env, sky, probes, player, bloom, light, bones, gpu, timings }
    }

    /// Each toggle by the name `config.ini` gives it.
    fn toggles(&mut self) -> [(&'static str, &mut bool); 13] {
        [
            ("wireframe", &mut self.wireframe),
            ("cull", &mut self.cull),
            ("z_up", &mut self.z_up),
            ("textures", &mut self.textured),
            ("lit", &mut self.lit),
            ("env", &mut self.env),
            ("sky", &mut self.sky),
            ("balls", &mut self.probes),
            ("player", &mut self.player),
            ("bloom", &mut self.bloom),
            ("bones", &mut self.bones),
            ("gpu", &mut self.gpu),
            ("timings", &mut self.timings),
        ]
    }

    /// The `[view]` section's lines.
    fn to_ini(mut self) -> Vec<(String, String)> {
        let light = format!("{}, {}", self.light[0], self.light[1]);
        let mut lines: Vec<(String, String)> = self.toggles().into_iter().map(|(name, on)| (name.to_string(), on.to_string())).collect();
        lines.push(("light".to_string(), light));
        lines
    }

    /// The settings the `[view]` section's lines give, the defaults standing in for any missing or unreadable.
    fn from_ini(lines: &[(String, String)]) -> Self {
        let mut settings = Self::default();
        for (key, value) in lines {
            if key == "light" {
                let parts: Vec<f32> = value.split(',').filter_map(|v| v.trim().parse().ok()).collect();
                if let [yaw, pitch] = parts[..] {
                    settings.light = [yaw, pitch];
                }
                continue;
            }
            let on = match value.to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => Some(true),
                "false" | "0" | "no" | "off" => Some(false),
                _ => None,
            };
            if let (Some(on), Some((_, slot))) = (on, settings.toggles().into_iter().find(|(name, _)| name == key)) {
                *slot = on;
            }
        }
        settings
    }

    fn apply(self, s: &mut MeshPreviewState) {
        let Self { wireframe, cull, z_up, textured, lit, env, sky, probes, player, bloom, light, bones, gpu, timings } = self;
        (s.wireframe, s.cull, s.z_up, s.textured, s.lit, s.env, s.sky, s.probes, s.player, s.bloom, s.light, s.bones, s.gpu, s.timings) =
            (wireframe, cull, z_up, textured, lit, env, sky, probes, player, bloom, light, bones, gpu, timings);
    }
}

/// Where the views keep the settings the last of them was left with, and whether those are yet to be written to disk.
fn settings_key() -> egui::Id {
    egui::Id::unique("mesh preview settings")
}

#[cfg(test)]
thread_local! {
    /// The file a test keeps the settings in; none unless it names one, so tests never touch the app's own.
    static SETTINGS_FILE: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// The file the settings are kept in between runs: `config.ini` beside the program.
fn settings_file() -> Option<std::path::PathBuf> {
    #[cfg(test)]
    return SETTINGS_FILE.with(|f| f.borrow().clone());
    #[cfg(not(test))]
    crate::settings::config_path()
}

/// The section of `config.ini` the views keep their settings in.
const VIEW_SECTION: &str = "view";

/// The settings the app was last left with, if they were kept.
fn load_settings() -> Option<ViewSettings> {
    crate::settings::read_config_section(&settings_file()?, VIEW_SECTION).map(|lines| ViewSettings::from_ini(&lines))
}

/// Writes the settings into their section of `config.ini`, leaving the rest of the file as it was.
fn save_settings(settings: ViewSettings) {
    if let Some(path) = settings_file() {
        crate::settings::write_config_sections(&path, &[(VIEW_SECTION, settings.to_ini())]);
    }
}

/// Keeps `now` for the next view, and writes it to disk once it has changed and no button is held, so dragging the light
/// writes once when it is let go rather than every frame.
fn keep_settings(ctx: &egui::Context, now: ViewSettings) {
    let (kept, unsaved) = ctx.data(|d| d.get_temp::<(ViewSettings, bool)>(settings_key())).map_or((None, false), |(s, u)| (Some(s), u));
    let unsaved = unsaved || kept.is_some_and(|k| k != now);
    let save = unsaved && !ctx.input(|i| i.pointer.any_down());
    if save {
        save_settings(now);
    }
    ctx.data_mut(|d| d.insert_temp(settings_key(), (now, unsaved && !save)));
}

impl Default for MeshPreviewState {
    fn default() -> Self {
        Self { pose: navigate::Pose::default(), home: navigate::Pose::default(), goal: None, wireframe: false, cull: true, z_up: true, textured: true, lit: true, env: true, sky: true, probes: true, player: true, bloom: true, light: [-0.35, 0.95], shape: None, bones: false, gpu: true, timings: false, picture: None, shadow: None, shared: false }
    }
}

impl MeshPreviewState {
    /// A view from high above, as the game's camera looks at a level.
    pub fn looking_down() -> Self {
        let home = navigate::Pose { pitch: 0.95, ..navigate::Pose::default() };
        Self { pose: home, home, ..Self::default() }
    }
}

/// A toggle button that can be greyed out. Added as one widget, it moves to the next row whole where the row is full, as the
/// toolbar's other buttons do; a nested area (`add_enabled_ui`) would take whatever width is left and break its word.
fn toggle(ui: &mut egui::Ui, enabled: bool, value: &mut bool, text: &str) -> egui::Response {
    let mut response = ui.add_enabled(enabled, egui::Button::selectable(*value, text));
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response
}

/// The timings in a box at the picture's top left: the card's stretches, then the processor's, in milliseconds.
fn show_timings(painter: &egui::Painter, rect: Rect, timings: &wgpu_view::Timings, frame: f32) {
    let font = egui::FontId::monospace(11.0);
    let mut lines = vec![format!("frame {:>7.2} ms  {:>5.0} fps", frame * 1000.0, 1.0 / frame.max(1e-4))];
    let total = |list: &[(&str, f64)]| list.iter().map(|(_, ms)| ms).sum::<f64>();
    lines.push(format!("card {:>8.3} ms", total(&timings.card)));
    lines.extend(timings.card.iter().filter(|(_, ms)| *ms >= 0.0005).map(|(name, ms)| format!("  {name:<24} {ms:>7.3}")));
    lines.push(format!("processor {:>3.3} ms", total(&timings.processor)));
    lines.extend(timings.processor.iter().map(|(name, ms)| format!("  {name:<24} {ms:>7.3}")));
    let text = lines.join("\n");
    let galley = painter.layout_no_wrap(text, font, Color32::from_rgb(230, 230, 235));
    let at = rect.left_top() + Vec2::new(8.0, 30.0);
    painter.rect_filled(Rect::from_min_size(at - Vec2::splat(4.0), galley.size() + Vec2::splat(8.0)), 4.0, Color32::from_black_alpha(170));
    painter.galley(at, galley, Color32::WHITE);
}

fn shape_color(i: usize, dark: bool) -> Color32 {
    let mut h: u32 = 2166136261 ^ (i as u32).wrapping_mul(2654435761);
    h ^= h >> 13;
    h = h.wrapping_mul(16777619);
    egui::ecolor::Hsva::new((h % 360) as f32 / 360.0, if dark { 0.35 } else { 0.45 }, if dark { 0.85 } else { 0.75 }, 1.0).into()
}

/// What a shape's texel is multiplied by, and how dark the plain light leaves its far side.
fn surface_tint(textured: bool, lit: bool, plain: Color32) -> ([f32; 3], f32) {
    // A texture carries its own shading, so the plain light darkens it less than it does a plain colour.
    let channels = [plain.r(), plain.g(), plain.b()];
    match (textured, lit) {
        (true, _) => ([1.0; 3], 0.45),
        (false, false) => (channels.map(|channel| channel as f32 / 255.0), 0.25),
        (false, true) => (channels.map(|channel| LINEAR[channel as usize] / LINEAR[255]), 0.25),
    }
}

#[derive(Clone, Copy)]
struct Camera {
    right: [f32; 3],
    up: [f32; 3],
    fwd: [f32; 3],
    eye: [f32; 3],
    focal: f32,
    center: Pos2,
    /// How far the eye is from what it looks at.
    distance: f32,
}

/// The way a yaw and a pitch look, down onto the model from above for a pitch over zero.
fn look(yaw: f32, pitch: f32, z_up: bool) -> [f32; 3] {
    let (cy, sy, cp, sp) = (yaw.cos(), yaw.sin(), pitch.cos(), pitch.sin());
    // The game's up is -Z: a model stands on z = 0 and rises into negative z.
    if z_up { norm([-cp * sy, cp * cy, sp]) } else { norm([-cp * sy, -sp, -cp * cy]) }
}

impl Camera {
    fn orbit(pose: &navigate::Pose, z_up: bool, target: [f32; 3], dist: f32, rect: Rect) -> Self {
        let fwd = look(pose.yaw, pose.pitch, z_up);
        // Taken from the yaw alone, the right stays level even looking straight down. The game's space is left-handed
        // (a model facing -Y with -Z up has its R_ bones at -X), as is the picture's right, up and forward, so the
        // right is up x forward: with right x forward, as for a right-handed space, every model was drawn mirrored.
        let (cy, sy) = (pose.yaw.cos(), pose.yaw.sin());
        let right = if z_up { [cy, sy, 0.0] } else { [-cy, 0.0, sy] };
        let up = norm(cross(fwd, right));
        let eye = [target[0] - fwd[0] * dist, target[1] - fwd[1] * dist, target[2] - fwd[2] * dist];
        let focal = rect.height() / (2.0 * (22.5_f32).to_radians().tan());
        Self { right, up, fwd, eye, focal, center: rect.center(), distance: dist }
    }

    fn project(&self, p: [f32; 3]) -> Option<(Pos2, f32)> {
        let d = [p[0] - self.eye[0], p[1] - self.eye[1], p[2] - self.eye[2]];
        let z = dot(d, self.fwd);
        if z <= 1e-3 {
            return None;
        }
        let x = dot(d, self.right) / z * self.focal;
        let y = dot(d, self.up) / z * self.focal;
        Some((Pos2::new(self.center.x + x, self.center.y - y), z))
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-9);
    [a[0] / l, a[1] / l, a[2] / l]
}

/// Sets the GPU preview up on the window's wgpu device, when the window is drawn with wgpu.
pub fn install_wgpu(state: &eframe::egui_wgpu::RenderState, ctx: &egui::Context) {
    wgpu_view::install(state, ctx);
}

pub struct MeshPreview;

impl MeshPreview {
    /// Whether the picture is drawn by the graphics card, the only way effects are drawn.
    pub fn draws_on_card(ctx: &egui::Context, state: &MeshPreviewState) -> bool {
        state.gpu && gpu::problem(ctx).is_none()
    }

    /// Whether the graphics card flies particles itself, and so can keep them from frame to frame.
    pub fn flies(ctx: &egui::Context) -> bool {
        gpu::flies(ctx)
    }

    /// Adds `ms` of the processor's work, named `name`, to the timings a preview shows.
    pub fn note(ctx: &egui::Context, name: &'static str, ms: f64) {
        gpu::note(ctx, name, ms);
    }

    /// The effects as triangles facing the camera, each run with its look and the textures its layers sample.
    /// `flies`: the graphics card flies and turns the plain cards itself, from each particle's birth.
    fn effect_scene(shown: &crate::ui::effects::Shown, cam: &Camera, flies: bool, materials: &Materials, wanted: &mut Vec<String>) -> gpu::EffectScene {
        use crate::ui::effects::sim;
        let pieces = sim::triangles(shown.frame, shown.meshes, cam.right, cam.up, cam.fwd, cam.eye, !flies);
        let flown = if flies { sim::particles(shown.frame) } else { sim::Particles::default() };
        let pool = shown.pool.filter(|_| flies);
        // A kept card run whose cards may reach more than this many pixels either side, seen from as far as the
        // camera stands from what it looks at, is drawn at half size.
        const LOW_RES_PIXELS: f32 = 40.0;
        let low = |r: &crate::ui::effects::pool::Run| r.model.is_none() && shown.looks[r.look].bend.is_none() && r.reach / cam.distance.max(1.0) * cam.focal > LOW_RES_PIXELS;
        // Each run as (first, count, model, flown, pooled, low, look, blend, cells).
        let runs = pieces
            .runs
            .iter()
            .map(|run| (run, false))
            .chain(flown.runs.iter().map(|run| (run, true)))
            .map(|(run, flown)| {
                let batch = &shown.frame.batches[run.batch];
                (run.first, run.count, run.model, flown, false, false, batch.look, batch.blend, batch.cells)
            })
            .chain(pool.into_iter().flat_map(|p| p.runs.iter().filter(|r| r.count > 0)).scan(0usize, |corners, r| {
                // As many models as the processor would draw at most, the farthest first.
                let each = r.model.and_then(|m| shown.meshes.get(m)).map_or(0, |m| m.corners.len().max(1));
                let count = sim::MAX_MODEL_VERTICES.saturating_sub(*corners).checked_div(each).map_or(r.count, |room| r.count.min(room));
                *corners += count * each;
                Some((r.first, count, r.model, false, true, low(r), r.look, r.blend, r.cells))
            }).filter(|run| run.1 > 0));
        let draws = runs
            .map(|(first, count, model, flown, pooled, low, look_at, blend, cells)| {
                let look = &shown.looks[look_at];
                let mut load = |path: Option<&String>| {
                    let path = path?;
                    ask(wanted, path);
                    materials.get(path).cloned().flatten()
                };
                let textures = look.layers.iter().map(|layer| load(layer.texture.as_ref())).collect();
                let shader_textures = look.shader.iter().flat_map(|s| s.0.textures.iter()).map(|t| load(t.path.as_ref())).collect();
                gpu::EffectDraw { first, count, model, flown, pooled, low, blend, look: look.clone(), cells, textures, shader_textures }
            })
            .collect();
        let physics = if flies { shown.frame.physics.clone() } else { Vec::new() };
        gpu::EffectScene { vertices: pieces.vertices, instances: pieces.instances, particles: flown.data, physics, models: shown.meshes.clone(), draws, time: shown.frame.time, pool: pool.cloned() }
    }

    pub fn show(ui: &mut egui::Ui, id: u64, mesh: &MeshData, state: &mut MeshPreviewState, materials: &Materials, wanted: &mut Vec<String>) {
        Self::show_posed(ui, id, mesh, None, state, materials, wanted);
    }

    /// The mesh as `motion` moves it, with its bones drawn over it when asked; the camera still frames the bind pose.
    pub fn show_posed(ui: &mut egui::Ui, id: u64, mesh: &MeshData, motion: Option<&Motion>, state: &mut MeshPreviewState, materials: &Materials, wanted: &mut Vec<String>) {
        Self::show_posed_in(ui, id, mesh, motion, &Room::default(), state, materials, wanted);
    }

    /// As [`Self::show_posed`], lit by the room's `.env` while its Env toggle is on.
    #[allow(clippy::too_many_arguments)]
    pub fn show_posed_in(ui: &mut egui::Ui, id: u64, mesh: &MeshData, motion: Option<&Motion>, room: &Room, state: &mut MeshPreviewState, materials: &Materials, wanted: &mut Vec<String>) {
        let backdrop = room.lighting.filter(|l| state.env && state.z_up && l.env.show_backdrop).and_then(|l| l.backdrop.as_deref())
            .map(|mesh| Placed { mesh, at: &[crate::parsers::model::pose::IDENTITY] });
        Self::show_all(ui, id, mesh, motion, backdrop.as_slice(), motion.and_then(|m| m.effects.as_ref()), room, state, materials, wanted);
    }

    /// The mesh with other still models standing around it, each at its places. Only the graphics card draws those;
    /// the software picture and picking see the mesh alone.
    #[allow(clippy::too_many_arguments)]
    pub fn show_placed(ui: &mut egui::Ui, id: u64, mesh: &MeshData, placed: &[Placed], effects: Option<&crate::ui::effects::Shown>, room: &Room, state: &mut MeshPreviewState, materials: &Materials, wanted: &mut Vec<String>) {
        Self::show_all(ui, id, mesh, None, placed, effects, room, state, materials, wanted);
    }

    /// Every material and texture drawn is pushed to `wanted`, decoded or not.
    #[allow(clippy::too_many_arguments)]
    fn show_all(ui: &mut egui::Ui, id: u64, mesh: &MeshData, motion: Option<&Motion>, placed: &[Placed], effects: Option<&crate::ui::effects::Shown>, room: &Room, state: &mut MeshPreviewState, materials: &Materials, wanted: &mut Vec<String>) {
        let dark = ui.visuals().dark_mode;
        let is_skeleton = mesh.indices.is_empty();
        let pose = motion.and_then(|m| m.pose).filter(|_| mesh.is_skinned());
        let joints = motion.map_or(&mesh.positions[..], |m| m.joints);
        let links = motion.map_or(&mesh.lines[..], |m| m.links);
        let pose_version = motion.map_or(0, |m| m.version);
        // A view shown for the first time takes the settings the last one was left with.
        if !state.shared {
            let kept = ui.ctx().data(|d| d.get_temp::<(ViewSettings, bool)>(settings_key())).map(|(s, _)| s);
            // The first view since the app started takes what it was last left with.
            if let Some(settings) = kept.or_else(load_settings) {
                settings.apply(state);
            }
            state.shared = true;
        }
        ui.horizontal_wrapped(|ui| {
            if is_skeleton {
                crate::ui::components::badge(ui, &format!("{} bones", mesh.positions.len()));
            } else {
                crate::ui::components::badge(ui, &format!("{} triangles", mesh.triangle_count()));
                crate::ui::components::badge(ui, &format!("{} vertices", mesh.positions.len()));
            }
            let size = [mesh.max[0] - mesh.min[0], mesh.max[1] - mesh.min[1], mesh.max[2] - mesh.min[2]];
            crate::ui::components::badge(ui, &format!("{:.0}×{:.0}×{:.0}", size[0], size[1], size[2]));
            if !is_skeleton {
                ui.toggle_value(&mut state.wireframe, "Wireframe");
                ui.toggle_value(&mut state.cull, "Cull").on_hover_text("Hide triangles facing away from the camera");
            }
            if mesh.materials.iter().any(|m| m.is_some()) {
                ui.toggle_value(&mut state.textured, "Textures").on_hover_text("Draw each shape with its material's colour texture");
            }
            if !is_skeleton {
                ui.toggle_value(&mut state.lit, "Lit").on_hover_text("Light the model with its normal and gloss maps and cast a shadow; shift-drag moves the light");
                if let Some(lighting) = room.lighting {
                    let hint = format!("Light with {}: its sun, its colour and its environment cubes. Off, the preview's own lights stand in.", lighting.path);
                    toggle(ui, state.lit, &mut state.env, "Env").on_hover_text(hint).on_disabled_hover_text("Turn Lit on to light with the area's environment");
                    toggle(ui, state.lit && state.env, &mut state.sky, "Sky")
                        .on_hover_text("Show the area's specular cube behind the model: the light each way it comes from")
                        .on_disabled_hover_text("Turn Lit and Env on to see the area's sky");
                    if lighting.env.player_light.iter().any(|c| *c > 0.0) {
                        toggle(ui, state.lit && state.env, &mut state.player, "Player")
                            .on_hover_text("Light with the light the area has the player carry, as if the player stood in front of the model on the camera's side")
                            .on_disabled_hover_text("Turn Lit and Env on to light with the area's player light");
                    }
                    toggle(ui, state.lit && state.env, &mut state.bloom, "Bloom")
                        .on_hover_text("The area's bloom: the glow it spreads around bright light")
                        .on_disabled_hover_text("Turn Lit and Env on to see the area's bloom");
                }
                toggle(ui, state.lit, &mut state.probes, "Balls")
                    .on_hover_text("Show a mirror ball and a grey ball lit as the model is, and what the light is made of")
                    .on_disabled_hover_text("Turn Lit on to see the reference balls");
            }
            if !is_skeleton && !links.is_empty() {
                ui.toggle_value(&mut state.bones, "Bones").on_hover_text("Draw the skeleton over the model");
            }
            if !is_skeleton {
                match gpu::problem(ui.ctx()) {
                    None => {
                        ui.toggle_value(&mut state.gpu, "GPU").on_hover_text("Draw with the graphics card: smooth edges, a finer shadow and effects. Turn off to draw in software");
                        if state.gpu && gpu::can_measure(ui.ctx()) {
                            ui.toggle_value(&mut state.timings, "Timings").on_hover_text("Show how long each stretch of the picture takes on the graphics card and the processor, averaged over the last frames");
                        }
                    }
                    Some(problem) => {
                        ui.label(egui::RichText::new("Software").weak()).on_hover_text(format!("The graphics card cannot draw this view: {}.", problem));
                    }
                }
            }
            ui.toggle_value(&mut state.z_up, "-Z up").on_hover_text("The game's own up axis; turn off for a model made Y-up");
            if ui.button("Reset view").clicked() {
                state.goal = Some(state.home);
                state.light = MeshPreviewState::default().light;
            }
            if mesh.shapes.len() > 1 {
                // A row too narrow for the picker would widen the viewport past the window instead of wrapping.
                if ui.available_size_before_wrap().x < 210.0 {
                    ui.end_row();
                }
                egui::ComboBox::from_id_salt(("mesh_shape", id))
                    .selected_text(state.shape.and_then(|s| mesh.shapes.get(s)).map(|s| s.0.clone()).unwrap_or_else(|| "All shapes".into()))
                    .width(200.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut state.shape, None, "All shapes");
                        for (i, (name, _, count)) in mesh.shapes.iter().enumerate() {
                            ui.selectable_value(&mut state.shape, Some(i), format!("{} · {} tris", name, count));
                        }
                    });
            }
        });
        keep_settings(ui.ctx(), ViewSettings::of(state));

        let avail = ui.available_size();
        let size = Vec2::new(avail.x.max(200.0), avail.y.max(280.0));
        let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        // Frame the bounding box; the camera turns about its centre until it is moved.
        let (low, high) = motion.and_then(|m| m.bounds).unwrap_or((mesh.min, mesh.max));
        let centre = [(low[0] + high[0]) * 0.5, (low[1] + high[1]) * 0.5, (low[2] + high[2]) * 0.5];
        let radius = (0..3).map(|k| high[k] - low[k]).fold(0.0_f32, f32::max).max(1.0) * 0.5;
        // A moving model reaches out of the box its bind pose fills, so the camera stands further back from it.
        let frame = navigate::Frame { centre, radius, distance: radius * if motion.is_some() { 3.3 } else { 2.6 }, z_up: state.z_up };
        let (tri_start, tri_end) = match state.shape.and_then(|s| mesh.shapes.get(s)) {
            Some((_, start, count)) => (*start, start + count),
            None => (0, mesh.triangle_count()),
        };
        let undrawn = |shape: usize| state.textured && mesh.materials.get(shape).and_then(|m| materials.get(m.as_ref()?)).and_then(|m| m.as_deref()).is_some_and(|m| m.hidden);
        let drawn: Vec<(usize, usize)> = match mesh.shapes.is_empty() {
            true => vec![(tri_start, tri_end)],
            false => mesh.shapes.iter().enumerate().filter(|(i, _)| !undrawn(*i)).map(|(_, (_, start, count))| (*start.max(&tri_start), (start + count).min(tri_end))).filter(|(first, end)| first < end).collect(),
        };
        let gizmo = navigate::steer(ui, &resp, rect, &frame, state, |eye, ray| navigate::pick(vertices(mesh, pose).0, &mesh.indices, drawn.into_iter().flat_map(|(first, end)| first..end), eye, ray));

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, if dark { Color32::from_rgb(22, 22, 28) } else { Color32::from_rgb(240, 240, 246) });
        let cam = frame.camera(&state.pose, rect);
        lab::record_camera(ui.ctx(), &cam, rect);
        let (fwd, right, up) = (cam.fwd, cam.right, cam.up);

        let grid_c = if dark { Color32::from_rgb(45, 45, 54) } else { Color32::from_rgb(210, 210, 220) };
        let floor = if state.z_up { high[2] } else { low[1] };
        let step = (radius * 2.0 / 8.0).max(1.0);
        let bone_c = if dark { Color32::from_rgb(229, 192, 123) } else { Color32::from_rgb(170, 110, 0) };
        let draw_bones = |painter: &egui::Painter, width: f32| {
            let placed: Vec<Option<Pos2>> = joints.iter().map(|p| cam.project(*p).map(|(p, _)| p)).collect();
            for (a, b) in links {
                if let (Some(Some(p)), Some(Some(q))) = (placed.get(*a), placed.get(*b)) {
                    painter.line_segment([*p, *q], Stroke::new(width, bone_c));
                }
            }
            for p in placed.iter().flatten() {
                painter.circle_filled(*p, width + 1.0, bone_c);
            }
        };

        if is_skeleton {
            // Bones are drawn as lines, not into a picture, so their ground is a patch of lines too.
            for i in -8..=8 {
                let o = i as f32 * step;
                let (a, b, c, d) = if state.z_up {
                    ([centre[0] + o, centre[1] - 8.0 * step, floor], [centre[0] + o, centre[1] + 8.0 * step, floor], [centre[0] - 8.0 * step, centre[1] + o, floor], [centre[0] + 8.0 * step, centre[1] + o, floor])
                } else {
                    ([centre[0] + o, floor, centre[2] - 8.0 * step], [centre[0] + o, floor, centre[2] + 8.0 * step], [centre[0] - 8.0 * step, floor, centre[2] + o], [centre[0] + 8.0 * step, floor, centre[2] + o])
                };
                for (p, q) in [(a, b), (c, d)] {
                    if let (Some((p, _)), Some((q, _))) = (cam.project(p), cam.project(q)) {
                        painter.line_segment([p, q], Stroke::new(1.0_f32, grid_c));
                    }
                }
            }
            draw_bones(&painter, 2.0);
            gizmo.draw(&painter, dark);
            return;
        }

        let total = tri_end - tri_start;
        let stride = (total / MAX_TRIS).max(1);
        let lit = state.lit;
        let light = norm([fwd[0] * -0.4 + right[0] * 0.5 + up[0] * 0.75, fwd[1] * -0.4 + right[1] * 0.5 + up[1] * 0.75, fwd[2] * -0.4 + right[2] * 0.5 + up[2] * 0.75]);
        let shape_of = |tri: usize| mesh.shapes.iter().position(|(_, s, c)| tri >= *s && tri < s + c).unwrap_or(0);
        let shape_materials: Vec<Option<&Material>> = mesh
            .materials
            .iter()
            .map(|material| {
                let material = material.as_ref().filter(|_| state.textured)?;
                ask(wanted, material);
                materials.get(material).and_then(Option::as_deref)
            })
            .collect();
        let hidden = |tri: usize| shape_materials.get(shape_of(tri)).copied().flatten().is_some_and(|m| m.hidden);
        if state.gpu {
            // A room with an environment is lit from where its `.env` puts the light; the preview's own light turns otherwise.
            let lighting = room.lighting.filter(|_| state.z_up && state.env);
            if lighting.is_some_and(|l| {
                let env = &l.env;
                (env.world.clouds.intensity > 0. && l.noise.is_some() && env.world.clouds.velocity != [0.; 2])
                    || env.rain[0] > 0.
                    || (env.fog_enabled && env.world.fog.turbulence > 0.)
                    || (env.world.wind[3] > 0. && mesh.materials.iter().flatten().any(|name| {
                        materials.get(name).and_then(Option::as_ref).is_some_and(|m| m.shading.water || m.shading.wind)
                    }))
            }) {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
            }
            let key = match lighting {
                Some(lighting) => lighting.env.toward_light(),
                None => look(state.light[0], state.light[1], state.z_up).map(|axis| -axis),
            };
            let fill = norm([0, 1, 2].map(|i| -fwd[i] + right[i] * 0.6 + up[i] * 0.15));
            let reach = (0..3).map(|k| (high[k] - low[k]).powi(2)).sum::<f32>().sqrt().max(1.0) * 0.55;
            let shown = match state.shape.filter(|s| *s < mesh.shapes.len()) {
                Some(s) => s..s + 1,
                None => 0..mesh.shapes.len(),
            };
            let mut draws: Vec<gpu::Draw> = shown
                .map(|i| {
                    let (_, start, count) = &mesh.shapes[i];
                    let material = mesh.materials.get(i).cloned().flatten().filter(|_| state.textured).and_then(|m| materials.get(&m).cloned().flatten());
                    let (tint, darkest) = surface_tint(material.as_ref().is_some_and(|m| m.colour.is_some()), lit, shape_color(i, dark));
                    gpu::Draw { first: start * 3, count: count * 3, hidden: material.as_ref().is_some_and(|m| m.hidden), material, tint, darkest }
                })
                .collect();
            if mesh.shapes.is_empty() {
                let (tint, darkest) = surface_tint(false, lit, shape_color(0, dark));
                draws.push(gpu::Draw { first: 0, count: mesh.indices.len(), material: None, tint, darkest, hidden: false });
            }
            let world_up = if state.z_up { [0.0, 0.0, -1.0] } else { [0.0, 1.0, 0.0] };
            // The card skins the mesh when it can: the bind pose goes once and each pose sends only its bone matrices.
            let on_card = pose.filter(|_| gpu::skins(ui.ctx()));
            let (positions, normals, tangents) = vertices(mesh, if on_card.is_some() { None } else { pose });
            let view = gpu::View {
                mesh,
                positions,
                normals,
                tangents,
                pose: if on_card.is_some() { gpu::BIND_POSE } else { pose_version },
                skinning: on_card.map(|p| &p.skinning[..]),
                draws,
                cam: &cam,
                rect,
                lit,
                cull: state.cull,
                wireframe: state.wireframe,
                dark,
                key,
                fill,
                up: world_up,
                flat_light: light,
                centre,
                target: frame.target(&state.pose),
                radius,
                reach,
                z_up: state.z_up,
                floor,
                step,
                line: grid_c,
                effects: effects.map(|shown| {
                    let started = std::time::Instant::now();
                    let scene = Self::effect_scene(shown, &cam, gpu::flies(ui.ctx()), materials, wanted);
                    gpu::note(ui.ctx(), "effect cards", started.elapsed().as_secs_f64() * 1000.0);
                    scene
                }),
                extras: placed
                    .iter()
                    .filter(|p| !p.at.is_empty() && !p.mesh.indices.is_empty())
                    .map(|p| gpu::Extra { mesh: p.mesh, draws: extra_draws(p.mesh, state.textured, lit, dark, materials, wanted), placed: p.at })
                    .collect(),
                decals: decal_draws(room.decals, state.textured, materials, wanted),
                lighting: lighting.cloned(),
            };
            let timings = gpu::timings(ui.ctx(), state.timings);
            let light_colour = lighting.map_or(wgpu_view::KEY_LIGHT, |l| l.env.light);
            let player = lighting.filter(|l| state.player && l.env.player_light.iter().any(|c| *c > 0.0)).map(|l| (player_spot(centre, radius, floor, fwd, world_up), l.env.player_light));
            if gpu::draw(&painter, view, gpu::Surround { sky: state.sky, probes: state.probes, player: player.map(|(spot, _)| spot), bloom: state.bloom }) {
                if state.bones {
                    draw_bones(&painter, 1.5);
                }
                // An area with its sun turned off has no light to place.
                if lit && light_colour.iter().any(|c| *c > 0.0) {
                    let moved = light_ball(ui, &painter, &cam, centre, radius, key, light_colour, resp.id, lighting.is_none());
                    state.light = turn_light(state.light, moved);
                }
                if let Some((spot, colour)) = player.filter(|_| lit) {
                    player_ball(ui, &painter, &cam, spot, floor, state.z_up, colour, resp.id);
                }
                if lit && state.probes {
                    light_summary(&painter, rect, lighting.map(|l| &**l), key, world_up, player.is_some(), dark);
                }
                gizmo.draw(&painter, dark);
                if let Some(timings) = timings.filter(|_| state.timings) {
                    show_timings(&painter, rect, &timings, ui.input(|i| i.stable_dt));
                    ui.ctx().request_repaint();
                }
                return;
            }
        }
        let (positions, normals, tangents) = vertices(mesh, pose);
        let projected: Vec<Option<(Pos2, f32)>> = positions.iter().map(|p| cam.project(*p)).collect();
        // Below 1.5 pixels a point, edges are drawn at twice the size and averaged down by the sampler.
        let scale = ui.ctx().pixels_per_point() * if ui.ctx().pixels_per_point() < 1.5 { 2.0 } else { 1.0 };
        let (width, height) = ((rect.width() * scale).round().clamp(1.0, 4096.0) as usize, (rect.height() * scale).round().clamp(1.0, 4096.0) as usize);
        let to_raster = |p: Pos2| [(p.x - rect.left()) * scale, (p.y - rect.top()) * scale];
        let mut tris: Vec<ScreenTriangle> = Vec::with_capacity(total / stride + 1);
        let mut tri = tri_start;
        while tri < tri_end {
            let corners = [mesh.indices[tri * 3] as usize, mesh.indices[tri * 3 + 1] as usize, mesh.indices[tri * 3 + 2] as usize];
            if let ([Some(Some(a)), Some(Some(b)), Some(Some(c))], false) = (corners.map(|i| projected.get(i)), hidden(tri)) {
                let area = (b.0.x - a.0.x) * (c.0.y - a.0.y) - (b.0.y - a.0.y) * (c.0.x - a.0.x);
                // The game's front faces wind clockwise on the screen: with y growing down, a positive area.
                if !(state.cull && area < 0.0) {
                    let world = corners.map(|i| positions[i]);
                    let [pa, pb, pc] = world;
                    let (ab, ac) = ([pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]], [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]]);
                    let n = norm(cross(ab, ac));
                    // Winding does not say which side is out, so the face is taken to look at the camera, as every drawn one does.
                    let face = if dot(n, [cam.eye[0] - pa[0], cam.eye[1] - pa[1], cam.eye[2] - pa[2]]) < 0.0 { n.map(|axis| -axis) } else { n };
                    let normal = corners.map(|i| {
                        let own = normals[i];
                        match dot(own, face) {
                            agreement if agreement > 0.2 => own,
                            agreement if agreement < -0.2 => own.map(|axis| -axis),
                            _ => face,
                        }
                    });
                    let shape = shape_of(tri);
                    let uv = corners.map(|i| mesh.uvs[i]);
                    let (du, dv) = ([uv[1][0] - uv[0][0], uv[2][0] - uv[0][0]], [uv[1][1] - uv[0][1], uv[2][1] - uv[0][1]]);
                    let spread = du[0] * dv[1] - du[1] * dv[0];
                    let share = spread.abs() / (area.abs() * scale * scale).max(1e-6);
                    let material = shape_materials.get(shape).copied().flatten();
                    let colour = material.and_then(|m| m.colour.as_ref());
                    // A corner with no tangent of its own takes the triangle's, worked out from how its texture is laid over it.
                    let across = [0, 1, 2].map(|i| (ab[i] * dv[1] - ac[i] * dv[0]) / spread);
                    let down = [0, 1, 2].map(|i| (ac[i] * du[0] - ab[i] * du[1]) / spread);
                    let laid = if spread.abs() > 1e-12 { [across[0], across[1], across[2], dot(cross(face, across), down).signum()] } else { [0.0; 4] };
                    let tangent = corners.map(|i| if tangents[i][3] != 0.0 { tangents[i] } else { laid });
                    let (tint, darkest) = surface_tint(colour.is_some(), lit, shape_color(shape, dark));
                    tris.push(ScreenTriangle {
                        points: [to_raster(a.0), to_raster(b.0), to_raster(c.0)],
                        inv_depth: [1.0 / a.1, 1.0 / b.1, 1.0 / c.1],
                        uv,
                        shade: normal.map(|normal| darkest + (1.0 - darkest) * (dot(normal, light) * 0.5 + 0.5)),
                        tint,
                        texture: colour.map(|texture| texture.level(share)),
                        cut_out: colour.is_some_and(|texture| texture.cut_out),
                        world,
                        normal,
                        tangent,
                        surface: material.and_then(|m| m.surface.as_ref()).filter(|_| lit).map(|(map, packing)| (map.level(share), *packing)),
                        glow: material.and_then(|m| m.glow.as_ref()).map(|g| (g.texture.level(share), g.mask.as_ref().map(|mask| mask.level(share)), g.colour)),
                    });
                }
            }
            tri += stride;
        }

        let lights = lit.then(|| {
            let key = look(state.light[0], state.light[1], state.z_up).map(|axis| -axis);
            let reach = (0..3).map(|k| (high[k] - low[k]).powi(2)).sum::<f32>().sqrt().max(1.0) * 0.55;
            // The shadow depends on the light and the shapes drawn, not on the camera, so orbiting reuses it.
            let mut hasher = std::hash::DefaultHasher::new();
            std::hash::Hash::hash(&(pose_version, state.light.map(f32::to_bits), state.z_up, state.shape, stride, shape_materials.iter().map(|m| m.is_some_and(|m| m.hidden)).collect::<Vec<_>>()), &mut hasher);
            let cast = std::hash::Hasher::finish(&hasher);
            if state.shadow.as_ref().is_none_or(|(drawn, _)| *drawn != cast) {
                let casting = (tri_start..tri_end).step_by(stride).filter(|tri| !hidden(*tri)).map(|tri| [0, 1, 2].map(|corner| positions[mesh.indices[tri * 3 + corner] as usize]));
                state.shadow = Some((cast, Arc::new(ShadowMap::new(casting, key, centre, reach))));
            }
            let fill = norm([0, 1, 2].map(|i| -fwd[i] + right[i] * 0.6 + up[i] * 0.15));
            let world_up = if state.z_up { [0.0, 0.0, -1.0] } else { [0.0, 1.0, 0.0] };
            Lights { key, fill, eye: cam.eye, up: world_up, shadow: state.shadow.as_ref().map(|(_, map)| map.clone()).expect("the shadow was just made") }
        });
        // A ray through each pixel: the one through the picture's corner, and how it turns a pixel across and a pixel down.
        let (reach, middle) = (cam.focal * scale, to_raster(cam.center));
        let ground = Ground {
            eye: cam.eye,
            corner: [0, 1, 2].map(|i| fwd[i] * reach - right[i] * middle[0] + up[i] * middle[1]),
            across: right,
            down: up.map(|axis| -axis),
            reach,
            axis: if state.z_up { 2 } else { 1 },
            level: floor,
            step,
            line: grid_c,
            shaded: if state.z_up { cam.eye[2] < floor } else { cam.eye[1] > floor },
        };

        // The picture changes only when the view, the size, the light or the textures on hand do, so it is drawn once and kept.
        let mut hasher = std::hash::DefaultHasher::new();
        let p = &state.pose;
        let view = [p.yaw, p.pitch, p.zoom, p.focus[0], p.focus[1], p.focus[2], rect.width(), rect.height(), scale, state.light[0], state.light[1]];
        std::hash::Hash::hash(&(view.map(f32::to_bits), pose_version, state.cull, state.z_up, state.shape, lit, dark, tris.len()), &mut hasher);
        std::hash::Hash::hash(&shape_materials.iter().map(|m| m.map_or(0, |m| m as *const Material as usize)).collect::<Vec<_>>(), &mut hasher);
        let key = std::hash::Hasher::finish(&hasher);
        if state.picture.as_ref().is_none_or(|(drawn, _)| *drawn != key) {
            let image = rasterize(width, height, &tris, lights.as_ref(), Some(&ground));
            match &mut state.picture {
                Some((drawn, texture)) => {
                    *drawn = key;
                    texture.set(image, egui::TextureOptions::LINEAR);
                }
                None => state.picture = Some((key, ui.ctx().load_texture(format!("mesh_preview:{}", id), image, egui::TextureOptions::LINEAR))),
            }
        }
        if let Some((_, texture)) = &state.picture {
            painter.image(texture.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }

        if state.wireframe {
            if tris.len() <= MAX_WIRE_TRIS {
                let wire = if dark { Color32::from_rgba_unmultiplied(255, 255, 255, 70) } else { Color32::from_rgba_unmultiplied(0, 0, 0, 70) };
                let mut segs = Vec::with_capacity(tris.len() * 3);
                for triangle in &tris {
                    let pts = triangle.points.map(|p| rect.left_top() + Vec2::new(p[0], p[1]) / scale);
                    segs.push(egui::Shape::line_segment([pts[0], pts[1]], Stroke::new(1.0_f32, wire)));
                    segs.push(egui::Shape::line_segment([pts[1], pts[2]], Stroke::new(1.0_f32, wire)));
                    segs.push(egui::Shape::line_segment([pts[2], pts[0]], Stroke::new(1.0_f32, wire)));
                }
                painter.extend(segs);
            } else {
                painter.text(rect.left_top() + Vec2::new(8.0, 28.0), egui::Align2::LEFT_TOP, format!("wireframe off: more than {} triangles", MAX_WIRE_TRIS), egui::FontId::proportional(11.0), Color32::from_rgb(245, 158, 11));
            }
        }
        if state.bones {
            draw_bones(&painter, 1.5);
        }
        if stride > 1 {
            painter.text(rect.left_top() + Vec2::new(8.0, 8.0), egui::Align2::LEFT_TOP, format!("showing every {}th triangle", stride), egui::FontId::proportional(11.0), Color32::from_rgb(245, 158, 11));
        }
        if let Some(lights) = &lights {
            let moved = light_ball(ui, &painter, &cam, centre, radius, lights.key, wgpu_view::KEY_LIGHT, resp.id, true);
            state.light = turn_light(state.light, moved);
        }
        gizmo.draw(&painter, dark);
    }
}

/// What lights the picture, in a box beside the reference balls: the area's sun, its cubes and the player's light, or the
/// preview's own lights. `toward` is the way to the key light and `up` the world's up.
#[allow(clippy::too_many_arguments)]
fn light_summary(painter: &egui::Painter, rect: Rect, lighting: Option<&lighting::Lighting>, toward: [f32; 3], up: [f32; 3], player: bool, dark: bool) {
    let lines = summary_lines(lighting, toward, up, player);
    let font = egui::FontId::proportional(11.0);
    let (text_colour, weak) = if dark { (Color32::from_gray(225), Color32::from_gray(150)) } else { (Color32::from_gray(30), Color32::from_gray(100)) };
    let line_height = 15.0;
    let left = rect.left() + gpu::PROBE_MARGIN * 2.0 + gpu::PROBE_RADIUS * 4.4;
    let top = rect.bottom() - gpu::PROBE_MARGIN - line_height * lines.len() as f32;
    let galleys: Vec<_> = lines.iter().enumerate().map(|(i, (_, text))| painter.layout_no_wrap(text.clone(), font.clone(), if i == 0 { text_colour } else { weak })).collect();
    let width = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max) + 22.0;
    let back = Rect::from_min_size(Pos2::new(left - 6.0, top - 4.0), Vec2::new(width + 12.0, line_height * lines.len() as f32 + 6.0));
    painter.rect_filled(back, 4.0, if dark { Color32::from_black_alpha(150) } else { Color32::from_white_alpha(190) });
    for (i, ((swatch, _), galley)) in lines.iter().zip(galleys).enumerate() {
        let y = top + i as f32 * line_height;
        if let Some(colour) = swatch {
            let rgb = light_display(*colour).map(|c| (c * 255.0) as u8);
            let square = Rect::from_min_size(Pos2::new(left, y + 2.0), Vec2::splat(10.0));
            painter.rect_filled(square, 2.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
            painter.rect_stroke(square, 2.0, Stroke::new(1.0, Color32::from_black_alpha(120)), egui::StrokeKind::Inside);
        }
        painter.galley(Pos2::new(left + if swatch.is_some() { 16.0 } else { 0.0 }, y), galley, text_colour);
    }
}

/// The lines `light_summary` shows, each with the colour of the light it names when it names one.
fn summary_lines(lighting: Option<&lighting::Lighting>, toward: [f32; 3], up: [f32; 3], player: bool) -> Vec<(Option<[f32; 3]>, String)> {
    let rgb = |c: [f32; 3]| format!("{:.2} {:.2} {:.2}", c[0], c[1], c[2]);
    let height = dot(toward, up).clamp(-1.0, 1.0).asin().to_degrees();
    let Some(lighting) = lighting else {
        return vec![
            (None, "The preview's own lights".to_string()),
            (Some(wgpu_view::KEY_LIGHT), format!("Key {} · {:.0}° up · drag the ball", rgb(wgpu_view::KEY_LIGHT), height)),
            (Some(wgpu_view::FILL_LIGHT), format!("Fill {} · beside the camera", rgb(wgpu_view::FILL_LIGHT))),
            (None, "Sky over ground stands in for the cubes".to_string()),
        ];
    };
    let env = &lighting.env;
    let name = lighting.path.rsplit('/').next().unwrap_or(&lighting.path);
    let mut lines = vec![(None, format!("Lit as in {}", name))];
    lines.push(match env.light.iter().any(|c| *c > 0.0) {
        true => (Some(env.light), format!("Sun {} · {:.0}° up{}", rgb(env.light), height, if env.shadows { " · shadows" } else { "" })),
        false => (None, "No sun: only the cubes light it".to_string()),
    });
    lines.push(match (lighting.diffuse.is_some(), lighting.specular.is_some()) {
        (true, true) => (None, format!("Cubes × {:.2}{}", env.env_brightness, if env.direct_light_env_ratio > 0.0 { format!(", sun back through them × {:.2}", env.direct_light_env_ratio) } else { String::new() })),
        _ => (None, "Cubes not read: the sky over ground stands in".to_string()),
    });
    if env.player_light.iter().any(|c| *c > 0.0) {
        let how = if player { "in front of the model, no shadow" } else { "off" };
        lines.push((Some(env.player_light), format!("Player light {} · {}", rgb(env.player_light), how)));
    }
    if (env.exposure - 1.0).abs() > 1e-3 {
        lines.push((None, format!("Exposure × {:.2}", env.exposure)));
    }
    lines
}

/// The light's yaw and pitch after a drag of `d` points, as shift-dragging the picture turns it.
fn turn_light(light: [f32; 2], d: Vec2) -> [f32; 2] {
    if d == Vec2::ZERO {
        return light;
    }
    [light[0] + d.x * 0.01, (light[1] + d.y * 0.01).clamp(0.1, 1.5)]
}

/// How bright a ball is drawn for the light's colour: its hue at full strength, through the display's curve.
fn light_display(colour: [f32; 3]) -> [f32; 3] {
    let peak = colour.into_iter().fold(1e-6_f32, f32::max);
    colour.map(|c| (c.max(0.0) / peak).powf(1.0 / 2.2))
}

/// The key light as a shaded ball in its own colour, out past the model on the side it shines from, with a dashed line to the
/// model's centre; faint while the model stands between it and the camera. Returns how far it was dragged, when it can be moved.
#[allow(clippy::too_many_arguments)]
fn light_ball(ui: &egui::Ui, painter: &egui::Painter, cam: &Camera, centre: [f32; 3], radius: f32, toward: [f32; 3], colour: [f32; 3], id: egui::Id, movable: bool) -> Vec2 {
    let at = [0, 1, 2].map(|i| centre[i] + toward[i] * radius * 1.6);
    let (Some((ball, depth)), Some((middle, middle_depth))) = (cam.project(at), cam.project(centre)) else { return Vec2::ZERO };
    let size = 9.0;
    let sense = if movable { egui::Sense::click_and_drag() } else { egui::Sense::hover() };
    let response = ui.interact(Rect::from_center_size(ball, Vec2::splat(size * 2.0 + 6.0)), id.with("light ball"), sense);
    let rgb = light_display(colour);
    let hint = format!("Key light · {:.2} {:.2} {:.2}", colour[0], colour[1], colour[2]);
    let response = response.on_hover_text(if movable { format!("{}\nDrag to move it (or shift-drag the picture)", hint) } else { format!("{}\nFrom the area's environment", hint) });
    if response.hovered() && movable {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    let alpha = if depth > middle_depth { 0.45 } else { 1.0 };
    paint_ball(painter, ball, middle, size, rgb, alpha, response.hovered() || response.dragged());
    if movable && response.dragged() { response.drag_delta() } else { Vec2::ZERO }
}

/// A ball of `rgb` at `ball` with a dashed line to `to`, `alpha` opaque, with a glow around it while `lit_up`.
#[allow(clippy::too_many_arguments)]
fn paint_ball(painter: &egui::Painter, ball: Pos2, to: Pos2, size: f32, rgb: [f32; 3], alpha: f32, lit_up: bool) {
    let paint = |shade: f32, white: f32, a: f32| {
        let c = rgb.map(|c| ((c * shade) * (1.0 - white) + white).clamp(0.0, 1.0) * 255.0);
        Color32::from_rgba_unmultiplied(c[0] as u8, c[1] as u8, c[2] as u8, (a * alpha * 255.0) as u8)
    };
    painter.add(egui::Shape::dashed_line(&[ball, to], Stroke::new(1.0, paint(1.0, 0.0, 0.6)), 4.0, 4.0));
    if lit_up {
        painter.circle_filled(ball, size + 6.0, paint(1.0, 0.0, 0.25));
    }
    painter.circle_filled(ball, size + 1.5, Color32::from_rgba_unmultiplied(0, 0, 0, (150.0 * alpha) as u8));
    // Rings from the dark rim in toward a highlight up and to the left, so the ball reads as round.
    for step in 0..6 {
        let t = step as f32 / 5.0;
        let off = Vec2::new(-1.0, -1.0) * size * 0.32 * t;
        painter.circle_filled(ball + off, size * (1.0 - 0.72 * t), paint(0.5 + 0.5 * t, (t - 0.6).max(0.0) * 1.5, 1.0));
    }
}

/// Where the area's player light stands for a model of `radius` about `centre` on the floor at `floor`: the `.env` gives
/// only the light's colour and intensity, so it stands as a player near the model would, on the floor between the model and
/// the camera (`fwd` is the camera's view), its light raised over the player's head, reaching a few times the model's size.
fn player_spot(centre: [f32; 3], radius: f32, floor: f32, fwd: [f32; 3], up: [f32; 3]) -> gpu::PlayerLight {
    let back = fwd.map(|v| -v);
    let rise = dot(back, up);
    let mut flat = [0, 1, 2].map(|i| back[i] - up[i] * rise);
    if dot(flat, flat) < 1e-6 {
        // Looking straight down: any way along the floor will do.
        flat = if up[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let off = dot(flat, up);
        flat = [0, 1, 2].map(|i| flat[i] - up[i] * off);
    }
    let flat = norm(flat);
    let axis = if up[2] != 0.0 { 2 } else { 1 };
    let mut ground = centre;
    ground[axis] = floor;
    let at = [0, 1, 2].map(|i| ground[i] + flat[i] * radius * PLAYER_AWAY + up[i] * radius * PLAYER_HEIGHT);
    gpu::PlayerLight { at, reach: radius * PLAYER_REACH, centre }
}

/// How far the player's light stands from the model along the floor, how high it is, and how far it reaches, in the
/// model's radii.
const PLAYER_AWAY: f32 = 1.3;
const PLAYER_HEIGHT: f32 = 1.4;
const PLAYER_REACH: f32 = 4.0;

/// The player's light as a small ball in its colour, with a dashed line down to the floor where the player stands.
#[allow(clippy::too_many_arguments)]
fn player_ball(ui: &egui::Ui, painter: &egui::Painter, cam: &Camera, spot: gpu::PlayerLight, floor: f32, z_up: bool, colour: [f32; 3], id: egui::Id) {
    let mut ground = spot.at;
    ground[if z_up { 2 } else { 1 }] = floor;
    let (Some((ball, depth)), Some((feet, _)), Some((_, middle_depth))) = (cam.project(spot.at), cam.project(ground), cam.project(spot.centre)) else { return };
    let size = 7.0;
    let response = ui.interact(Rect::from_center_size(ball, Vec2::splat(size * 2.0 + 6.0)), id.with("player light ball"), egui::Sense::hover());
    let response = response.on_hover_text(format!("Player light · {:.2} {:.2} {:.2}\nFrom the area's environment; it stands where a player near the model would", colour[0], colour[1], colour[2]));
    let alpha = if depth > middle_depth { 0.45 } else { 1.0 };
    paint_ball(painter, ball, feet, size, light_display(colour), alpha, response.hovered());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cache lets go of what a view does not ask for, so what is decoded is asked for as much as what is not.
    #[test]
    fn everything_drawn_is_asked_for_whether_decoded_or_not() {
        let known = Arc::new(Material { colour: None, surface: None, glow: None, shading: Default::default(), hidden: false });
        let materials: Materials = [("known".to_string(), Some(known)), ("unreadable".to_string(), None)].into();
        let names = ["known", "unreadable", "missing"];
        let mut mesh = span([-1.0; 3], [1.0; 3]);
        mesh.materials = names.iter().map(|name| Some(name.to_string())).collect();
        mesh.shapes = names.iter().map(|name| (name.to_string(), 0, 0)).collect();
        let mut wanted = Vec::new();
        extra_draws(&mesh, true, true, true, &materials, &mut wanted);
        assert_eq!(wanted, names);
        let to_world = crate::parsers::model::pose::IDENTITY;
        let decals: Vec<Decal> = names.iter().map(|name| Decal { material: name.to_string(), to_world, uv: [0.0, 0.0, 1.0, 1.0], multiply: false, lit: false }).collect();
        wanted.clear();
        assert_eq!(decal_draws(&decals, true, &materials, &mut wanted).len(), 1);
        assert_eq!(wanted, names);
        // The picture itself, through the view a mesh page shows.
        let ctx = egui::Context::default();
        wanted.clear();
        let _ = crate::ui::run_ui(&ctx, egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(640.0, 480.0))), ..Default::default() }, |ui| MeshPreview::show(ui, 1, &mesh, &mut MeshPreviewState { shared: true, textured: true, ..Default::default() }, &materials, &mut wanted));
        wanted.dedup();
        assert!(names.iter().all(|name| wanted.iter().any(|w| w == name)), "{wanted:?}");
    }

    /// The ball shows the light's hue at full strength: a warm key stays warm, a blue light blue, however bright either is.
    #[test]
    fn the_light_ball_keeps_the_lights_hue() {
        let warm = light_display(wgpu_view::KEY_LIGHT);
        assert_eq!(warm[0], 1.0);
        assert!(warm[0] > warm[1] && warm[1] > warm[2], "{:?}", warm);
        let blue = light_display([0.2, 0.4, 3.0]);
        assert_eq!(blue[2], 1.0);
        assert!(blue[0] < blue[1] && blue[1] < 1.0, "{:?}", blue);
        assert_eq!(light_display([0.0; 3]), [0.0; 3]);
    }

    /// The player's light stands on the camera's side of the model, over the floor, close enough to reach the model.
    #[test]
    fn the_player_light_stands_between_the_model_and_the_camera() {
        let (centre, radius, floor, up) = ([10.0, 20.0, -50.0], 50.0, 0.0, [0.0, 0.0, -1.0]);
        // The camera looks along +x and down.
        let fwd = norm([1.0, 0.0, 0.6]);
        let spot = player_spot(centre, radius, floor, fwd, up);
        assert!(spot.at[0] < centre[0] - radius, "{:?} should stand toward the camera, at lower x", spot.at);
        assert!((spot.at[1] - centre[1]).abs() < 1e-3, "{:?}", spot.at);
        assert!(spot.at[2] < floor - radius, "{:?} should be raised over the floor (up is -z)", spot.at);
        let to_centre = (0..3).map(|i| (spot.at[i] - centre[i]).powi(2)).sum::<f32>().sqrt();
        assert!(to_centre < spot.reach * 0.6, "the light at {} from the centre should reach well past it ({})", to_centre, spot.reach);
        // Straight down, it still stands somewhere off the model.
        let down = player_spot(centre, radius, floor, [0.0, 0.0, 1.0], up);
        assert!(down.at.iter().all(|v| v.is_finite()) && (down.at[0] - centre[0]).abs() > radius, "{:?}", down.at);
        let lines = summary_lines(Some(&lighting::Lighting { lamps: Default::default(), noise: None, weather: None, backdrop: None, path: "a/b.env".into(), env: crate::parsers::env::Environment { player_light: [1.0; 3], ..Default::default() }, diffuse: None, specular: None }), [0.0, 0.0, -1.0], up, true);
        assert!(lines.iter().any(|(_, l)| l.starts_with("Player light") && l.contains("in front of the model")), "{:?}", lines);
    }

    /// The settings a run leaves the views with are written to disk and taken by the first view of the next run.
    #[test]
    fn the_views_settings_outlast_the_app() {
        let file = std::env::temp_dir().join(format!("ggpk_view_settings_{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&file);
        SETTINGS_FILE.with(|f| *f.borrow_mut() = Some(file.clone()));
        let mut mesh = empty();
        mesh.positions = vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]];
        mesh.normals = vec![[0.0, 0.0, -1.0]; 3];
        mesh.indices = vec![0, 1, 2];
        let mesh = mesh.finish();
        let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), ..Default::default() };
        let show = |ctx: &egui::Context, state: &mut MeshPreviewState| {
            crate::ui::run_ui(ctx, input(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| MeshPreview::show(ui, 1, &mesh, state, &Materials::new(), &mut Vec::new()));
            });
        };
        // The first run: nothing kept yet, so the defaults, and nothing written until a setting changes.
        let run = egui::Context::default();
        let mut state = MeshPreviewState { gpu: false, ..Default::default() };
        show(&run, &mut state);
        assert!(!file.exists(), "nothing changed, so nothing is written");
        (state.bloom, state.wireframe, state.light) = (false, true, [0.3, 0.7]);
        show(&run, &mut state);
        assert!(file.exists(), "the changed settings are written");
        // The next run, with a fresh context, as after a restart.
        let next = egui::Context::default();
        let mut fresh = MeshPreviewState::default();
        show(&next, &mut fresh);
        let wanted = ViewSettings { gpu: false, bloom: false, wireframe: true, light: [0.3, 0.7], ..ViewSettings::default() };
        assert_eq!(ViewSettings::of(&fresh), wanted);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("[view]") && text.contains("bloom = false") && text.contains("light = 0.3, 0.7"), "{}", text);
        // A file with no view section leaves the defaults.
        std::fs::write(&file, "not a section").unwrap();
        let mut unread = MeshPreviewState::default();
        show(&egui::Context::default(), &mut unread);
        assert_eq!(ViewSettings::of(&unread), ViewSettings::default());
        let _ = std::fs::remove_file(&file);
        SETTINGS_FILE.with(|f| *f.borrow_mut() = None);
    }

    /// The view's settings read from their lines of `config.ini`, and written back as they were.
    #[test]
    fn the_views_settings_read_from_their_ini_lines() {
        let lines = [("bloom", "off"), ("light", "1.5, 0.2"), ("wireframe", "maybe"), ("unknown", "true")].map(|(k, v)| (k.to_string(), v.to_string()));
        let settings = ViewSettings::from_ini(&lines);
        assert!(!settings.bloom && settings.light == [1.5, 0.2]);
        assert_eq!(settings.wireframe, ViewSettings::default().wireframe, "an unreadable value keeps its default");
        assert_eq!(ViewSettings::from_ini(&settings.to_ini()), settings);
    }

    /// A toolbar toggle that no longer fits on its row moves to the next one whole, and is never broken a letter a line.
    #[test]
    fn toggles_wrap_whole_at_the_end_of_the_toolbar() {
        let ctx = egui::Context::default();
        let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), ..Default::default() };
        let mut heights = Vec::new();
        crate::ui::run_ui(&ctx, input(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.allocate_ui(Vec2::new(150.0, 400.0), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (i, name) in ["Wireframe", "Cull", "Textures", "Bloom", "Balls"].iter().enumerate() {
                            let mut on = i % 2 == 0;
                            heights.push(toggle(ui, i != 3, &mut on, name).rect.height());
                        }
                    });
                });
            });
        });
        let row = heights[0];
        assert!(heights.iter().all(|h| (h - row).abs() < 1.0), "every toggle one line high: {:?}", heights);
    }

    /// A model shown after another keeps the toggles and the light the last view was left with, but not its camera or shape.
    #[test]
    fn a_new_model_keeps_the_last_views_settings() {
        let mut mesh = empty();
        mesh.positions = vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]];
        mesh.normals = vec![[0.0, 0.0, -1.0]; 3];
        mesh.indices = vec![0, 1, 2];
        let mesh = mesh.finish();
        let ctx = egui::Context::default();
        let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), ..Default::default() };
        let show = |state: &mut MeshPreviewState| {
            crate::ui::run_ui(&ctx, input(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| MeshPreview::show(ui, 1, &mesh, state, &Materials::new(), &mut Vec::new()));
            });
        };
        let mut first = MeshPreviewState { gpu: false, ..Default::default() };
        show(&mut first);
        (first.wireframe, first.lit, first.bloom, first.sky, first.player, first.light, first.shape) = (true, false, false, false, false, [0.4, 0.5], Some(0));
        first.pose.pitch = 1.2;
        show(&mut first);
        let mut second = MeshPreviewState::default();
        show(&mut second);
        assert_eq!(ViewSettings::of(&second), ViewSettings::of(&first));
        assert_eq!((second.shape, second.pose.pitch), (None, MeshPreviewState::default().pose.pitch), "the camera and the shape are the model's own");
        // A view already shown keeps its own.
        second.cull = false;
        show(&mut second);
        assert!(!second.cull);
    }

    #[test]
    fn dragging_the_light_ball_turns_the_light_as_shift_drag_does() {
        assert_eq!(turn_light([-0.35, 0.95], Vec2::ZERO), [-0.35, 0.95]);
        let turned = turn_light([-0.35, 0.95], Vec2::new(10.0, 100.0));
        assert!((turned[0] - -0.25).abs() < 1e-6 && turned[1] == 1.5, "{:?}", turned);
    }

    #[test]
    fn projects_points_in_front_of_the_camera() {
        let cam = Camera { right: [1.0, 0.0, 0.0], up: [0.0, 1.0, 0.0], fwd: [0.0, 0.0, 1.0], eye: [0.0, 0.0, -10.0], focal: 100.0, center: Pos2::new(50.0, 50.0), distance: 10.0 };
        let (p, z) = cam.project([1.0, 2.0, 0.0]).unwrap();
        assert!((z - 10.0).abs() < 1e-6);
        assert!((p.x - 60.0).abs() < 1e-4 && (p.y - 30.0).abs() < 1e-4);
        assert!(cam.project([0.0, 0.0, -20.0]).is_none());
    }

    #[test]
    fn a_model_that_rises_into_negative_z_is_drawn_upright() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(400.0));
        let cam = Camera::orbit(&navigate::Pose::default(), true, [0.0, 0.0, -50.0], 300.0, rect);
        let (feet, _) = cam.project([0.0, 0.0, 0.0]).unwrap();
        let (head, _) = cam.project([0.0, 0.0, -100.0]).unwrap();
        assert!(head.y < feet.y, "the head ({}) should be above the feet ({}) on screen", head.y, feet.y);
    }

    #[test]
    fn materials_follow_the_runs_of_shapes_a_skinned_mesh_lists() {
        let mut mesh = empty();
        mesh.shapes = (0..4).map(|i| (format!("shape {}", i), i, 1)).collect();
        mesh.set_materials([(Some("Art/Textures/A.mat"), 2), (None, 1)].into_iter());
        assert_eq!(mesh.materials, vec![Some("art/textures/a.mat".to_string()), Some("art/textures/a.mat".to_string()), None, None]);
        assert_eq!(material_key("Art/Models/Thing.fmt"), None);
    }

    fn flat(points: [[f32; 2]; 3], depth: f32, tint: [f32; 3]) -> ScreenTriangle<'static> {
        ScreenTriangle { points, inv_depth: [1.0 / depth; 3], uv: [[0.0; 2]; 3], shade: [1.0; 3], tint, texture: None, cut_out: false, world: [[0.0; 3]; 3], normal: [[0.0, 0.0, -1.0]; 3], tangent: [[0.0; 4]; 3], surface: None, glow: None }
    }

    #[test]
    fn the_nearer_triangle_covers_the_farther_whatever_the_order() {
        let cover = [[0.0, 0.0], [40.0, 0.0], [0.0, 40.0]];
        let (near, far) = (flat(cover, 5.0, [1.0, 0.0, 0.0]), flat(cover, 9.0, [0.0, 0.0, 1.0]));
        for order in [[&near, &far], [&far, &near]] {
            let scene: Vec<ScreenTriangle> = order.iter().map(|t| flat(t.points, 1.0 / t.inv_depth[0], t.tint)).collect();
            let image = rasterize(40, 40, &scene, None, None);
            assert_eq!(image.pixels()[5 * 40 + 5], Color32::from_rgb(255, 0, 0));
            assert_eq!(image.pixels()[39 * 40 + 39], Color32::TRANSPARENT, "nothing covers the far corner");
        }
    }

    #[test]
    fn a_texel_under_half_alpha_shows_what_is_behind() {
        let mut image = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 255, 0, 255]));
        image.put_pixel(0, 0, image::Rgba([0, 255, 0, 0]));
        let texture = MeshTexture::new(&image);
        assert_eq!(texture.levels.iter().map(|l| (l.width, l.height)).collect::<Vec<_>>(), vec![(2, 2), (1, 1)]);
        assert!(texture.cut_out);

        let cover = [[0.0, 0.0], [160.0, 0.0], [0.0, 160.0]];
        let uv = [[0.0, 0.0], [2.0, 0.0], [0.0, 2.0]];
        let leaf = ScreenTriangle { uv, texture: Some(&texture.levels[0]), cut_out: true, ..flat(cover, 1.0, [1.0; 3]) };
        let picture = rasterize(80, 80, &[flat(cover, 4.0, [0.0, 0.0, 1.0]), leaf], None, None);
        assert_eq!(picture.pixels()[20 * 80 + 20], Color32::from_rgb(0, 0, 255), "the clear texel lets the triangle behind through");
        assert_eq!(picture.pixels()[20 * 80 + 60], Color32::from_rgb(0, 255, 0));
    }

    #[test]
    fn older_meshes_keep_directions_around_the_middle_byte_and_dolm_meshes_signed() {
        use AxisBytes::{Signed, Unsigned};
        let percent = |v: [f32; 3]| v.map(|axis| (axis * 100.0).round());
        assert_eq!(percent(direction([255, 128, 128], Unsigned)), [100.0, 0.0, 0.0]);
        assert_eq!(percent(direction([128, 128, 0], Unsigned)), [0.0, 0.0, -100.0]);
        assert_eq!(direction([128, 128, 128], Unsigned), [0.0; 3], "three middle bytes are no direction");
        assert_eq!((tangent([255, 128, 128, 255], Unsigned)[3], tangent([255, 128, 128, 1], Unsigned)[3]), (-1.0, 1.0));
        assert_eq!(percent(direction([127, 0, 0], Signed)), [100.0, 0.0, 0.0]);
        assert_eq!(percent(direction([0, 0, 129], Signed)), [0.0, 0.0, -100.0]);
        assert_eq!(direction([0, 0, 0], Signed), [0.0; 3]);
        assert_eq!((tangent([127, 0, 0, 127], Signed)[3], tangent([127, 0, 0, 129], Signed)[3]), (-1.0, 1.0));
    }

    #[test]
    fn a_dolm_mesh_reads_its_normals_as_signed_bytes() {
        use crate::parsers::model::dolm::{Mesh, ShapeExtents, Vertex};
        let vertex = |pos: [f32; 3]| Vertex { pos, normal: [0, 0, -127, -128], tangent: [127, 0, 0, 127], tex_coord0: Some([pos[0], pos[1]]), tail_float: None, skin_bones: None, skin_weights: None, skin_extra: None, tex_coord1: None, extra_vformat_6: None };
        let lod = Mesh { shape_extents: vec![ShapeExtents { start_index: 0, count_index: 3 }], indices: IndexBuffer::U16(vec![0, 1, 2]), vertices: vec![vertex([0.0; 3]), vertex([1.0, 0.0, 0.0]), vertex([0.0, 1.0, 0.0])] };
        let dolm = Dolm { c0h: 0, vertex_format: 0, lod_extents: Vec::new(), lods: vec![lod], extra_vformat_6: None, extra_vformat_6_c0h_2: None, extra_c0h_4: None, surface_area: None };
        let mut out = empty();
        append_dolm(&mut out, &dolm);
        assert_eq!(out.normals, vec![[0.0, 0.0, -1.0]; 3]);
        assert_eq!(out.tangents, vec![[1.0, 0.0, 0.0, -1.0]; 3]);
    }

    #[test]
    fn the_ground_is_ruled_to_the_horizon_and_hidden_by_what_stands_on_it() {
        // A camera 100 above the ground at z = 0, looking straight down it; -Z is up.
        let ground = Ground { eye: [0.0, 0.0, -100.0], corner: [-50.0, -50.0, 100.0], across: [1.0, 0.0, 0.0], down: [0.0, 1.0, 0.0], reach: 100.0, axis: 2, level: 0.0, step: 10.0, line: Color32::WHITE, shaded: true };
        let (on_a_line, depth) = ground.colour(50.0, 50.0, None).unwrap();
        assert!(on_a_line[3] > 200.0 && (depth - 0.01).abs() < 1e-6, "{:?} at {}", on_a_line, depth);
        assert_eq!(ground.colour(55.0, 55.0, None).unwrap().0[3], 0.0, "the middle of a square is clear");
        assert!(Ground { corner: [-50.0, -50.0, -100.0], ..ground }.colour(50.0, 50.0, None).is_none(), "a ray that looks up never meets the ground");

        // A pixel is sampled at its middle, so the corner ray starts half a pixel out to put one on a line.
        let ground = Ground { corner: [-50.5, -50.5, 100.0], ..ground };
        let cover = [[0.0, 0.0], [200.0, 0.0], [0.0, 200.0]];
        let picture = rasterize(100, 100, &[flat(cover, 50.0, [1.0, 0.0, 0.0])], None, Some(&ground));
        assert_eq!(picture.pixels()[50 * 100 + 50], Color32::from_rgb(255, 0, 0), "the triangle is nearer than the ground");
        let picture = rasterize(100, 100, &[], None, Some(&ground));
        assert!(picture.pixels()[50 * 100 + 50].a() > 200 && picture.pixels()[55 * 100 + 55].a() == 0);
    }

    #[test]
    fn the_far_ground_is_an_even_tone_that_fades_into_a_level_horizon() {
        let ground = Ground { eye: [0.0, 0.0, -100.0], corner: [-100.0, 100.0, -100.0], across: [1.0, 0.0, 0.0], down: [0.0, 0.0, 1.0], reach: 100.0, axis: 2, level: 0.0, step: 10.0, line: Color32::WHITE, shaded: true };
        let alpha = |x: f32, y: f32| ground.colour(x, y, None).map_or(0.0, |(ink, _)| ink[3]);
        let row: Vec<f32> = (0..200).map(|x| alpha(x as f32 + 0.5, 110.5)).collect();
        let (low, high) = row.iter().fold((f32::MAX, 0.0_f32), |(l, h), &a| (l.min(a), h.max(a)));
        assert!(high - low < 1.0 && low > 10.0, "a far row runs from {} to {}", low, high);
        assert!(alpha(30.5, 101.2) < low * 0.5 && alpha(170.5, 101.2) < low * 0.5, "the horizon fades");
    }

    #[test]
    fn a_shadow_falls_behind_what_stands_in_the_light() {
        let roof = [[-10.0, -10.0, -20.0], [10.0, -10.0, -20.0], [0.0, 10.0, -20.0]];
        let map = ShadowMap::new([roof].into_iter(), [0.0, 0.0, -1.0], [0.0, 0.0, -10.0], 30.0);
        assert_eq!(map.light([0.0, -2.0, 0.0]), 0.0, "the floor under the roof");
        assert_eq!(map.light([0.0, -2.0, -25.0]), 1.0, "above the roof");
        assert_eq!(map.light([25.0, 0.0, 0.0]), 1.0, "the floor beside it");
    }

    #[test]
    fn the_lit_picture_is_brighter_facing_the_key_light() {
        let map = Arc::new(ShadowMap::new(std::iter::empty(), [0.0, 0.0, -1.0], [0.0; 3], 10.0));
        let lights = Lights { key: [0.0, 0.0, -1.0], fill: [1.0, 0.0, 0.0], eye: [0.0, -50.0, -50.0], up: [0.0, 0.0, -1.0], shadow: map };
        let cover = [[0.0, 0.0], [40.0, 0.0], [0.0, 40.0]];
        let facing = |normal: [f32; 3]| rasterize(40, 40, &[ScreenTriangle { normal: [normal; 3], ..flat(cover, 5.0, [0.5; 3]) }], Some(&lights), None).pixels()[5 * 40 + 5];
        let (toward, away) = (facing([0.0, 0.0, -1.0]), facing([0.0, 0.0, 1.0]));
        assert!(toward.r() > away.r() + 60, "{:?} against {:?}", toward, away);
    }

    #[test]
    #[ignore]
    fn lit_picture_speed() {
        let texture = MeshTexture::new(&image::RgbaImage::from_fn(1024, 1024, |x, y| image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255])));
        let (cells, side) = (84, 1000.0 / 84.0);
        let mut scene = Vec::new();
        for (row, col) in (0..cells).flat_map(|row| (0..cells).map(move |col| (row, col))) {
            let (x, y) = (300.0 + col as f32 * side, 100.0 + row as f32 * side);
            for points in [[[x, y], [x + side, y], [x, y + side]], [[x + side, y], [x + side, y + side], [x, y + side]]] {
                let (uv, world) = (points.map(|p| [p[0] / 1000.0, p[1] / 1000.0]), points.map(|p| [p[0] / 10.0, p[1] / 10.0, 0.0]));
                scene.push(ScreenTriangle { uv, world, texture: Some(&texture.levels[0]), surface: Some((&texture.levels[0], SurfaceMap::NormalGlossAo)), tangent: [[1.0, 0.0, 0.0, 1.0]; 3], ..flat(points, 5.0, [1.0; 3]) });
            }
        }
        let map = Arc::new(ShadowMap::new(scene.iter().map(|t| t.world), [0.0, 0.0, -1.0], [80.0, 60.0, 0.0], 120.0));
        let lights = Lights { key: [0.0, 0.0, -1.0], fill: [1.0, 0.0, 0.0], eye: [80.0, 60.0, -300.0], up: [0.0, 0.0, -1.0], shadow: map };
        let ground = Ground { eye: [0.0, 0.0, -100.0], corner: [-800.0, -600.0, 1000.0], across: [1.0, 0.0, 0.0], down: [0.0, 1.0, 0.0], reach: 1000.0, axis: 2, level: 0.0, step: 10.0, line: Color32::WHITE, shaded: true };
        for (name, lights) in [("plain", None), ("lit", Some(&lights))] {
            let start = std::time::Instant::now();
            (0..10).for_each(|_| drop(std::hint::black_box(rasterize(1600, 1200, &scene, lights, Some(&ground)))));
            println!("{}: {:.1} ms a picture, {} triangles over a million pixels", name, start.elapsed().as_secs_f64() * 100.0, scene.len());
        }
    }

    #[test]
    #[ignore]
    fn normals_and_tangents_fit_real_models() {
        let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        for ext in ["fmt", "tgm", "smd"] {
            let (mut vertices, mut facing, mut along, mut handed) = (0usize, 0usize, 0usize, 0usize);
            for (path, bytes) in crate::parsers::real_files(ext, 80) {
                let Some(mesh) = crate::parsers::model::parse_model(&path, &bytes).ok().and_then(|model| extract(&model)) else { continue };
                let n = mesh.positions.len();
                let (mut face, mut across, mut down) = (vec![[0.0f32; 3]; n], vec![[0.0f32; 3]; n], vec![[0.0f32; 3]; n]);
                for t in mesh.indices.chunks(3).filter(|t| t.len() == 3) {
                    let [a, b, c] = [t[0], t[1], t[2]].map(|i| i as usize);
                    let (e1, e2) = (sub(mesh.positions[b], mesh.positions[a]), sub(mesh.positions[c], mesh.positions[a]));
                    let (s1, s2) = ([mesh.uvs[b][0] - mesh.uvs[a][0], mesh.uvs[b][1] - mesh.uvs[a][1]], [mesh.uvs[c][0] - mesh.uvs[a][0], mesh.uvs[c][1] - mesh.uvs[a][1]]);
                    let det = s1[0] * s2[1] - s2[0] * s1[1];
                    let normal = cross(e1, e2);
                    if dot(normal, normal) < 1e-12 || det.abs() < 1e-12 {
                        continue;
                    }
                    let (u, v) = (norm(std::array::from_fn(|k| (e1[k] * s2[1] - e2[k] * s1[1]) / det)), norm(std::array::from_fn(|k| (e2[k] * s1[0] - e1[k] * s2[0]) / det)));
                    for i in [a, b, c] {
                        (0..3).for_each(|k| (face[i][k], across[i][k], down[i][k]) = (face[i][k] + norm(normal)[k], across[i][k] + u[k], down[i][k] + v[k]));
                    }
                }
                for i in 0..n {
                    let (normal, tangent) = (mesh.normals[i], mesh.tangents[i]);
                    if [&face[i], &across[i], &down[i]].iter().any(|v| dot(**v, **v) < 0.25) || normal == [0.0; 3] || tangent == [0.0; 4] {
                        continue;
                    }
                    let t = [tangent[0], tangent[1], tangent[2]];
                    vertices += 1;
                    facing += (dot(normal, norm(face[i])) > 0.9) as usize;
                    along += (dot(t, norm(across[i])) > 0.8) as usize;
                    handed += (dot(cross(normal, t), down[i]) * tangent[3] > 0.0) as usize;
                }
            }
            let share = |count: usize| count as f32 / vertices.max(1) as f32;
            println!("{ext}: {vertices} vertices, {:.3} face out, {:.3} tangents along U, {:.3} handed right", share(facing), share(along), share(handed));
            assert!(share(facing) > 0.75 && share(along) > 0.85 && share(handed) > 0.85, "{ext}");
        }
    }

    #[test]
    fn dolm_shapes_come_from_the_drawn_lod() {
        use crate::parsers::model::dolm::{Mesh, ShapeExtents};
        let lod = |tris: u16, extents: &[(u32, u32)]| Mesh {
            shape_extents: extents.iter().map(|&(start_index, count_index)| ShapeExtents { start_index, count_index }).collect(),
            indices: IndexBuffer::U16(vec![0; tris as usize * 3]),
            vertices: Vec::new(),
        };
        let dolm = Dolm {
            c0h: 0,
            vertex_format: 0,
            lod_extents: Vec::new(),
            lods: vec![lod(2, &[(0, 6)]), lod(5, &[(0, 6), (6, 9)])],
            extra_vformat_6: None,
            extra_vformat_6_c0h_2: None,
            extra_c0h_4: None,
            surface_area: None,
        };
        let mut out = empty();
        out.indices = vec![0; 3];
        assert_eq!(append_dolm(&mut out, &dolm), vec![(1, 2), (3, 3)]);
        assert_eq!(out.triangle_count(), 6);
    }

    #[test]
    fn a_version_15_cell_lies_in_the_tile_by_its_place_in_the_grid() {
        use crate::parsers::model::{tgm, ModelFile};
        let mesh = extract(&ModelFile::Tgm(tgm::parse_tgm(&tgm::two_cell_tile()).unwrap())).unwrap();
        assert_eq!((mesh.min, mesh.max), ([0.0, 0.0, 0.0], [500.0, 250.0, 0.0]));
        assert_eq!(mesh.indices, vec![0, 1, 2, 1, 3, 2, 4, 5, 6, 5, 7, 6]);
        assert_eq!(mesh.positions[4..], [[250.0, 0.0, 0.0], [250.0, 250.0, 0.0], [500.0, 0.0, 0.0], [500.0, 250.0, 0.0]]);
        assert_eq!(mesh.shapes, vec![("main".to_string(), 0, 0), ("ground".to_string(), 0, 4)]);
        assert_eq!(mesh.normals[0], [0.0, 0.0, -1.0]);
    }

    #[test]
    fn shape_starts_become_ranges() {
        assert_eq!(ranges_from_starts([0, 4, 4].into_iter(), 10), vec![(0, 4), (4, 0), (4, 6)]);
        assert_eq!(ranges_from_starts([0, 20].into_iter(), 10), vec![(0, 10), (10, 0)]);
    }

    #[test]
    fn matrix_multiply_is_row_major() {
        let t = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [1.0, 2.0, 3.0, 1.0]];
        let r = mul(&t, &t);
        assert_eq!(r[3], [2.0, 4.0, 6.0, 1.0]);
    }
}
