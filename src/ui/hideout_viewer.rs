//! Hideouts and tiles in 3D: the room a hideout's tile set names, each slot filled with the tile its tag and size pick, built from the tiles' `.tgm` cells.

use crate::parsers::arm::{ArmFile, Direction, Slot, SlotK};
use crate::parsers::tdt::TdtHeader;
use crate::ui::links;
use crate::ui::mesh_preview::{Decal, MeshData, MeshPreview, MeshPreviewState, Placed, Turn};
use egui::{Color32, RichText};
use rayon::prelude::*;
use std::collections::HashMap;

mod play;
mod world;

pub use play::{DoodadEffects, SceneEffects, ScenePlay};

/// World units across one tile, and across one `.tgm` cell.
pub const TILE: f32 = crate::parsers::arm::WORLD_UNITS_PER_TILE;

/// A file's bytes, or none where the index lacks it.
pub type Bytes = Option<Vec<u8>>;

/// One file at a time, or many with each bundle read once.
pub struct Files<'a> {
    pub one: &'a dyn Fn(&str) -> Bytes,
    pub many: &'a dyn Fn(&[String]) -> Vec<Bytes>,
    /// The game tables' layout, to find the room's `.env` the way the game does; without it the folder's name is matched.
    pub schema: Option<&'a crate::dat::schema::Schema>,
}

/// Each placed tile's `.tgm` cells and where they sit in it, by tile.
type Cells = HashMap<usize, Vec<CellRef>>;

/// One `.tgm` of a tile: the file, where its south-west corner sits in the tile, which cell of the tile it is (row by row
/// from the south-west, east first), and the materials its `.tgt` gives each cell's shapes.
#[derive(Clone)]
struct CellRef {
    /// The mesh as drawn: the `.tgm` path, then the `.tgt` whose materials paint it.
    key: String,
    tgm: String,
    at: [f32; 2],
    cell: usize,
    paint: std::sync::Arc<Paint>,
}

/// For each cell of a tile, its shapes' materials in order: a material, then how many shapes in a row take it.
type Paint = Vec<Vec<(String, u32)>>;

/// The material of a cell's `shape`th shape.
fn painted(paint: &Paint, cell: usize, shape: usize) -> Option<String> {
    let mut left = shape as u32;
    for (material, count) in paint.get(cell)? {
        if left < *count {
            return Some(material.clone());
        }
        left -= count;
    }
    None
}

/// What the ground of a tile set stands at and is drawn in.
#[derive(Clone, Default)]
pub(crate) struct Terrain {
    /// World units from one storey to the next.
    pub storey: f32,
    /// The material of the tiles' ground: the first of the tile set's default ground in its `MaterialsList`.
    pub ground: Option<String>,
}

/// Tile cell meshes by path, read once however many rooms lay them, and whether the mesh holds the whole tile;
/// `None` where a path cannot be drawn.
type Meshes = HashMap<String, Option<(std::sync::Arc<MeshData>, bool)>>;

pub struct Hideout {
    pub name: String,
    /// The `.arm` room the tiles are placed by; none for a lone tile.
    pub room: Option<String>,
    pub ground: Option<MeshData>,
    /// Each tile drawn, with how many slots it fills.
    pub tiles: Vec<(String, usize)>,
    /// The `.tgt` files a lone tile is drawn from.
    pub graphics: Vec<String>,
    /// The room's doodads: each model once, with every place the room puts it.
    pub doodads: Vec<DoodadSet>,
    /// The room's decals, each a piece of its atlas laid on the ground below it.
    pub decals: Vec<Decal>,
    /// The room's light, from its `.env`.
    pub lighting: Option<std::sync::Arc<crate::ui::mesh_preview::lighting::Lighting>>,
    /// For a level, each room placed with how many cells it fills; empty for a hideout.
    pub rooms: Vec<(String, usize)>,
    /// For a level, too large to join into one mesh: each tile cell's mesh once, with every place it lies. `ground` then only spans it.
    pub ground_sets: Vec<DoodadSet>,
    /// What could not be drawn, a sentence each.
    pub left_out: Vec<String>,
    /// The doodads' effects, every copy's, once `gather_effects` has gathered them.
    pub effects: Option<SceneEffects>,
}

/// One doodad model, fixed in its bind pose, and the matrix (rows acting on a point) of each copy the room places.
pub struct DoodadSet {
    pub path: String,
    pub mesh: std::sync::Arc<MeshData>,
    pub placed: Vec<crate::parsers::model::pose::Mat4>,
    /// The effects each copy plays, when it plays any.
    pub effects: Option<std::sync::Arc<DoodadEffects>>,
}

/// Doodads stood so far, each model once, with the models that could not be read and how many stood on no ground.
#[derive(Default)]
pub(crate) struct Doodads {
    pub sets: Vec<DoodadSet>,
    pub unread: Vec<String>,
    pub aloft: usize,
}

impl Doodads {
    /// What could not be stood as it should, of `whose` doodads.
    pub fn notes(&self, whose: &str) -> Vec<String> {
        let mut notes = Vec::new();
        if !self.unread.is_empty() {
            let verb = if self.unread.len() == 1 { "names" } else { "name" };
            notes.push(format!("{} of {whose} doodads {verb} no model this view reads.", counted(self.unread.len(), "kind")));
        }
        if self.aloft > 0 {
            let verb = if self.aloft == 1 { "stands" } else { "stand" };
            notes.push(format!("{} {verb} where no ground was laid, at height 0.", counted(self.aloft, "doodad")));
        }
        notes
    }
}

/// A tile the tile set offers, with its weight for a random pick.
struct Candidate {
    path: String,
    header: TdtHeader,
    weight: u32,
}

/// Where a tile goes: its corner in tiles from the room's south-west corner, and how it lies there.
struct Placement {
    tile: usize,
    at: [i64; 2],
    lie: Lie,
    /// The storeys the slot's corners stand at: south-west, south-east, north-east, north-west.
    corners: [i32; 4],
}

/// One of the eight ways a tile can lie in a slot: mirrored east to west or not, then turned clockwise a quarter at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Lie {
    mirrored: bool,
    turns: u8,
}

impl Lie {
    const ALL: [Lie; 8] = [
        Lie { mirrored: false, turns: 0 },
        Lie { mirrored: false, turns: 1 },
        Lie { mirrored: false, turns: 2 },
        Lie { mirrored: false, turns: 3 },
        Lie { mirrored: true, turns: 0 },
        Lie { mirrored: true, turns: 1 },
        Lie { mirrored: true, turns: 2 },
        Lie { mirrored: true, turns: 3 },
    ];

    /// A tile's south, east, north and west edges as they face once it lies this way.
    fn edges<T: Copy>(self, [s, e, n, w]: [T; 4]) -> [T; 4] {
        let sides = if self.mirrored { [s, w, n, e] } else { [s, e, n, w] };
        std::array::from_fn(|i| sides[(i + self.turns as usize) % 4])
    }

    /// The width and height a tile of `size` takes up lying this way.
    fn size(self, [w, h]: [u32; 2]) -> [u32; 2] {
        if self.turns % 2 == 1 { [h, w] } else { [w, h] }
    }

    /// The turn and offset taking a point of a tile `w` by `h` world units across to where it lies in its footprint.
    fn transform(self, w: f32, h: f32) -> (Turn, [f32; 2]) {
        let (mut m, mut o, mut across) = (crate::ui::mesh_preview::UNTURNED, [0.0, 0.0], w);
        let mut then = |step: Turn, shift: [f32; 2]| {
            m = [[step[0][0] * m[0][0] + step[0][1] * m[1][0], step[0][0] * m[0][1] + step[0][1] * m[1][1]], [step[1][0] * m[0][0] + step[1][1] * m[1][0], step[1][0] * m[0][1] + step[1][1] * m[1][1]]];
            o = [step[0][0] * o[0] + step[0][1] * o[1] + shift[0], step[1][0] * o[0] + step[1][1] * o[1] + shift[1]];
        };
        if self.mirrored {
            then([[-1.0, 0.0], [0.0, 1.0]], [w, 0.0]);
        }
        let mut up = h;
        for _ in 0..self.turns {
            // A clockwise quarter turn takes the south edge to the west.
            then([[0.0, 1.0], [-1.0, 0.0]], [0.0, across]);
            std::mem::swap(&mut across, &mut up);
        }
        (m, o)
    }
}

impl Hideout {
    /// The hideout whose `.hideout` decoration file is at `path`, built by its folder's `master.tsi`.
    pub fn load(path: &str, files: &Files) -> Self {
        let json = (files.one)(path)
            .map(|b| crate::parsers::utils::decode_text_lossy(&b))
            .and_then(|text| serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}')).ok());
        let name = json.as_ref().and_then(|json| json["hideout_name"].as_str().map(str::to_string)).unwrap_or_else(|| file_name(path));
        let hash = json.as_ref().and_then(|json| json["hideout_hash"].as_u64()).and_then(|h| u16::try_from(h).ok());
        let folder = &path[..path.rfind('/').map_or(0, |i| i + 1)];
        let mut hideout = Hideout { name, ..Self::empty() };
        hideout.light(hash, folder, files);
        match Self::room_and_tiles(folder, files) {
            Ok((room, arm, kit, terrain)) => {
                hideout.room = Some(room);
                let mut placements = hideout.place(&arm, &kit.candidates);
                // The room's fill slots take the tile set's fill tiles and fill rooms; the rooms come built, to join its ground.
                let (fill_parts, mut fill_rooms) = hideout.fill_hideout(&kit, files, &arm, &mut placements, &terrain);
                hideout.build(&kit.candidates, &placements, files, &terrain, fill_parts);
                hideout.place_doodads(&arm, files, &mut fill_rooms);
                hideout.place_decals(&arm, files, &mut fill_rooms);
                // Each tile's own objects, the room's and its fill rooms'.
                let mut objects = TileObjects::default();
                objects.stand(&kit.candidates, &placements, files, &crate::parsers::model::pose::IDENTITY, terrain.storey);
                for fill in &fill_rooms {
                    objects.stand(&kit.candidates, &fill.placements, files, &fill.to_room, terrain.storey);
                }
                let (sets, notes) = objects.into_parts();
                hideout.doodads.extend(sets);
                hideout.left_out.extend(notes);
            }
            Err(why) => hideout.left_out.push(why),
        }
        hideout.effects = SceneEffects::gather(&hideout.doodads);
        hideout
    }

    /// Nothing placed yet, for a note to go in.
    pub fn empty() -> Self {
        Hideout { name: String::new(), room: None, ground: None, tiles: Vec::new(), graphics: Vec::new(), doodads: Vec::new(), decals: Vec::new(), lighting: None, rooms: Vec::new(), ground_sets: Vec::new(), left_out: Vec::new(), effects: None }
    }

    /// The tile at `path` alone.
    pub fn tile(path: &str, files: &Files) -> Self {
        let mut hideout = Hideout { name: file_name(path), ..Self::empty() };
        match crate::parsers::tdt::read_tile(path, files.one) {
            Ok(header) => {
                hideout.graphics = header.tgts.clone();
                hideout.build(&[Candidate { path: path.to_string(), header, weight: 1 }], &[Placement { tile: 0, at: [0, 0], lie: Lie::default(), corners: [0; 4] }], files, &Terrain::default(), Vec::new());
            }
            Err(why) => hideout.left_out.push(format!("The tile cannot be read: {why}.")),
        }
        hideout.effects = SceneEffects::gather(&hideout.doodads);
        hideout
    }

    fn room_and_tiles(folder: &str, files: &Files) -> Result<(String, ArmFile, Kit, Terrain), String> {
        let kit = Kit::read(&format!("{folder}master.tsi"), files)?;
        let room = kit.rooms.rooms.first().map(|r| r.arm_file.clone()).ok_or("The room set names no room.")?;
        let arm = crate::parsers::arm::parse(&text_of(&room, files).unwrap_or_default()).map_err(|e| format!("The room cannot be read: {e}."))?;
        let terrain = kit.terrain(files);
        Ok((room, arm, kit, terrain))
    }
}

/// What a `master.tsi` builds with: its settings, its room set and the tiles its tile set offers.
pub(crate) struct Kit {
    pub tsi: crate::parsers::text_formats::tsi::TsiFile,
    pub folder: String,
    pub rooms: crate::parsers::text_formats::rs::RsFile,
    candidates: Vec<Candidate>,
    /// The `.gft`'s fill tiles by ground type section, as places in `candidates`; they carry `FILL_TAG`, so no slot asks for them.
    pub fills: Vec<(String, Vec<usize>)>,
    /// The `.gft`'s fill rooms by the same sections: small rooms of tiles and doodads laid over fill as a tile is.
    pub fill_rooms: Vec<(String, Vec<FillRoom>)>,
    /// The ground type the level's outside and void stand on: its `.gt`'s name, which names a fill section.
    pub outer: Option<String>,
}

/// A room a `.gft` section offers as fill, with its weight against the section's tiles and the lies it names (none: any).
pub(crate) struct FillRoom {
    pub path: String,
    pub arm: ArmFile,
    /// Its size in tiles, unturned.
    pub size: [u32; 2],
    pub weight: u32,
    pub rotations: Vec<String>,
}

/// A fill room built into a hideout's room: its room, its tiles, where it lies in the room, and its own ground in its own
/// units, to stand its doodads on.
struct FillBuilt<'k> {
    arm: &'k ArmFile,
    placements: Vec<Placement>,
    to_room: crate::parsers::model::pose::Mat4,
    ground: Option<MeshData>,
}

/// The tag fill tiles are given among the candidates, which no slot's tag can be.
pub(crate) const FILL_TAG: &str = "\u{1}fill";

pub(crate) fn text_of(path: &str, files: &Files) -> Option<String> {
    (files.one)(path).map(|b| crate::parsers::utils::decode_text_lossy(&b))
}

impl Kit {
    pub fn read(master: &str, files: &Files) -> Result<Kit, String> {
        let text = |p: &str| text_of(p, files);
        let folder = master[..master.rfind('/').map_or(0, |i| i + 1)].to_string();
        let folder = folder.as_str();
        let tsi = crate::parsers::text_formats::tsi::parse(&text(master).ok_or("There is no master.tsi beside this file, so its room is unknown.")?).map_err(|e| format!("The master.tsi cannot be read: {e}."))?;
        let setting = |key: &str| tsi.entries.iter().find(|e| e.key.eq_ignore_ascii_case(key)).map(|e| beside(folder, &e.value));
        let room_set = setting("RoomSet").ok_or("The master.tsi names no room set.")?;
        let rooms = crate::parsers::text_formats::rs::parse(&text(&room_set).unwrap_or_default()).map_err(|e| format!("The room set cannot be read: {e}."))?;
        let tile_set = setting("TileSet").ok_or("The master.tsi names no tile set.")?;
        let mut entries = Vec::new();
        let (mut queue, mut seen) = (vec![tile_set], Vec::new());
        while let Some(set) = queue.pop() {
            if seen.iter().any(|s: &String| s.eq_ignore_ascii_case(&set)) {
                continue;
            }
            let parsed = crate::parsers::text_formats::tst::parse(&text(&set).unwrap_or_default()).map_err(|e| format!("The tile set {set} cannot be read: {e}."))?;
            let here = &set[..set.rfind('/').map_or(0, |i| i + 1)];
            queue.extend(parsed.includes.iter().map(|i| beside(here, i)));
            entries.extend(parsed.tdt_files);
            seen.push(set);
        }
        let paths: Vec<String> = entries.iter().map(|e| e.tdt_file.clone()).collect();
        let read: HashMap<String, Vec<u8>> = paths.iter().cloned().zip((files.many)(&paths)).filter_map(|(p, b)| Some((p.to_ascii_lowercase(), b?))).collect();
        let fetch = |p: &str| read.get(&p.to_ascii_lowercase()).cloned().or_else(|| (files.one)(p));
        let mut candidates: Vec<Candidate> = entries
            .into_iter()
            .filter_map(|e| {
                let header = crate::parsers::tdt::read_tile(&e.tdt_file, &fetch).ok()?;
                Some(Candidate { path: e.tdt_file, header, weight: e.weight.unwrap_or(1).max(1) })
            })
            .collect();
        // Fill tiles and fill rooms, by ground type section.
        let gft = setting("FillTiles").and_then(|p| text(&p)).and_then(|t| crate::parsers::text_formats::gft::parse(&t).ok());
        let (mut fills, mut fill_rooms) = (Vec::new(), Vec::new());
        for section in gft.map(|g| g.sections).unwrap_or_default() {
            let (mut tiles, mut arms) = (Vec::new(), Vec::new());
            for file in &section.files {
                if file.path.to_ascii_lowercase().ends_with(".arm") {
                    let Some(arm) = text(&file.path).and_then(|t| crate::parsers::arm::parse(&t).ok()) else { continue };
                    let Slot::K(k) = &arm.root_slot else { continue };
                    let size = [k.width, k.height];
                    arms.push(FillRoom { path: file.path.clone(), arm, size, weight: file.weight.max(1), rotations: file.rotations.clone() });
                    continue;
                }
                let Ok(mut header) = crate::parsers::tdt::read_tile(&file.path, &|p: &str| (files.one)(p)) else { continue };
                header.tag = FILL_TAG.to_string();
                tiles.push(candidates.len());
                candidates.push(Candidate { path: file.path.clone(), header, weight: file.weight.max(1) });
            }
            fills.push((section.name.clone(), tiles));
            fill_rooms.push((section.name, arms));
        }
        let outer = setting("OuterGroundType").and_then(|p| text(&p)).and_then(|t| crate::parsers::text_formats::gt::parse(&t).ok()).map(|g| g.name);
        Ok(Kit { tsi, folder: folder.to_string(), rooms, candidates, fills, fill_rooms, outer })
    }

    /// How high the tile set's storeys stand and what its ground is drawn in.
    pub fn terrain(&self, files: &Files) -> Terrain {
        let storey = self.number("StoreyHeight").unwrap_or(0.0) * STOREY_UNIT;
        let list = self.tsi.entries.iter().find(|e| e.key.eq_ignore_ascii_case("MaterialsList")).map(|e| beside(&self.folder, &e.value));
        let mtd = list.and_then(|l| text_of(&l, files)).and_then(|t| crate::parsers::text_formats::mtd::parse(&t).ok());
        // The default ground is the group without a name, else the first.
        let ground = mtd.and_then(|m| {
            let group = m.groups.iter().find(|g| g.name.is_none()).or(m.groups.first())?;
            Some(crate::ui::links::normalize(&group.entries.first()?.mat_file))
        });
        Terrain { storey, ground }
    }

    /// The fill tiles of a ground type's section, by name, case ignored.
    pub fn fill(&self, section: &str) -> &[usize] {
        self.fills.iter().find(|(name, _)| name.eq_ignore_ascii_case(section)).map_or(&[], |(_, tiles)| tiles.as_slice())
    }

    /// The fill rooms of a ground type's section, by name, case ignored.
    pub fn fill_rooms(&self, section: &str) -> &[FillRoom] {
        self.fill_rooms.iter().find(|(name, _)| name.eq_ignore_ascii_case(section)).map_or(&[], |(_, rooms)| rooms.as_slice())
    }

    /// A setting of the `master.tsi` as a number.
    pub fn number(&self, key: &str) -> Option<f32> {
        self.tsi.entries.iter().find(|e| e.key.eq_ignore_ascii_case(key)).and_then(|e| e.value.split_whitespace().next()?.parse().ok())
    }
}

impl Hideout {

    /// The tile for each of the room's slots and how it lies: one of its tag whose edges match the slot's once turned or mirrored, by weight where several do.
    fn place(&mut self, arm: &ArmFile, candidates: &[Candidate]) -> Vec<Placement> {
        let mut missing = 0;
        let mut placements = Vec::new();
        for (row, slots) in arm.grid.iter().enumerate() {
            for (col, slot) in slots.iter().enumerate() {
                let Slot::K(k) = slot else { continue };
                let tag = k.slot_tag.as_deref().unwrap_or("");
                let want = k.edges.each_ref().map(|e| edge_name(e.edge.as_deref().unwrap_or("")));
                let heights = k.corners.each_ref().map(|c| c.height);
                let mut options: Vec<(usize, Lie, usize)> = Vec::new();
                for (i, candidate) in candidates.iter().enumerate().filter(|(_, c)| c.header.tag.eq_ignore_ascii_case(tag)) {
                    // A tile lists its edges in the order a room's slot does.
                    let have = candidate.header.edges.each_ref().map(|e| edge_name(e));
                    for lie in Lie::ALL.into_iter().filter(|lie| lie.size(candidate.header.size) == [k.width, k.height]) {
                        let edges = lie.edges(have.each_ref()).iter().zip(&want).filter(|(a, b)| edges_meet(a, b)).count();
                        // A tile models its own corners' storeys, so it fits where they rise as the slot's do.
                        let own = lie.corners(candidate.header.corners.map(i32::from));
                        let level = (0..4).all(|c| heights[c] - own[c] == heights[0] - own[0]);
                        options.push((i, lie, edges * 2 + level as usize));
                    }
                }
                // The best fit, which is all four edges and the corners' storeys unless the tile set has no such tile.
                let best = options.iter().map(|o| o.2).max();
                options.retain(|o| Some(o.2) == best);
                if options.is_empty() {
                    missing += 1;
                    continue;
                }
                let mut fits: Vec<usize> = options.iter().map(|o| o.0).collect();
                fits.dedup();
                let tile = pick(&fits, candidates, col, row);
                let mut lies: Vec<Lie> = options.iter().filter(|o| o.0 == tile).map(|o| o.1).collect();
                // A tile is mirrored only where its edges need it; between turns that fit alike the pick is random, as the game's is.
                if lies.iter().any(|lie| !lie.mirrored) {
                    lies.retain(|lie| !lie.mirrored);
                }
                let lie = lies[(col * 31 + row * 17) % lies.len()];
                placements.push(Placement { tile, at: corner(col, row, k), lie, corners: k.corners.each_ref().map(|c| c.height) });
            }
        }
        if missing > 0 {
            self.left_out.push(format!("{missing} slots have no tile of their tag and size in the tile set."));
        }
        placements
    }

    /// Reads every placed tile's cells, once each, and joins them and the `extra` parts already built into one mesh.
    fn build(&mut self, candidates: &[Candidate], placements: &[Placement], files: &Files, terrain: &Terrain, extra: Vec<Part>) {
        let mut meshes = Meshes::new();
        let tiles = std::mem::take(&mut self.tiles);
        let cells = self.read_cells(candidates, placements, files, &mut meshes, terrain.ground.as_deref());
        // The fill rooms' tiles, counted before, join this room's.
        for (path, uses) in tiles {
            match self.tiles.iter_mut().find(|t| t.0 == path) {
                Some(t) => t.1 += uses,
                None => self.tiles.push((path, uses)),
            }
        }
        self.tiles.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut laid = lay(candidates, placements, &cells, &meshes, &mut Bent::new(), terrain.storey);
        laid.extend(extra);
        let parts: Vec<_> = laid.iter().map(|(_, _, mesh, m, o)| (&**mesh, *m, *o)).collect();
        if parts.iter().any(|(mesh, _, _)| mesh.triangle_count() > 0) {
            self.ground = Some(crate::ui::mesh_preview::assemble(&parts));
        } else if !self.tiles.is_empty() {
            self.left_out.push("The tiles placed here hold no ground of their own.".to_string());
        }
    }

    /// Loads each doodad the room names once and stands every copy on the ground where the room puts it.
    fn place_doodads(&mut self, arm: &ArmFile, files: &Files, fill_rooms: &mut [FillBuilt]) {
        let mut doodads = Doodads::default();
        self.stand_doodads(arm, files, &mut doodads, &crate::parsers::model::pose::IDENTITY, &|_| true);
        // A fill room's doodads stand on its own ground, found in its own units, then are carried into the room.
        for fill in fill_rooms.iter_mut() {
            let scratch = Hideout { ground: fill.ground.take(), ..Self::empty() };
            scratch.stand_doodads(fill.arm, files, &mut doodads, &fill.to_room, &|_| true);
            fill.ground = scratch.ground;
        }
        self.left_out.extend(doodads.notes("the room's"));
        self.doodads = doodads.sets;
    }

    /// Stands the room's doodads on its ground, into `into`, each carried by `to_world` from the room into the world; those
    /// at a spot `keep` refuses are left to the room that holds the spot.
    pub(crate) fn stand_doodads(&self, arm: &ArmFile, files: &Files, into: &mut Doodads, to_world: &crate::parsers::model::pose::Mat4, keep: &dyn Fn([f32; 2]) -> bool) {
        if arm.doodads.is_empty() {
            return;
        }
        let heights = self.ground.as_ref().map(Heights::new);
        for doodad in &arm.doodads {
            let [x, y] = doodad_spot(doodad);
            if !keep([x, y]) {
                continue;
            }
            let path = links::normalize(&doodad.ao_file);
            if into.unread.iter().any(|p| p.eq_ignore_ascii_case(&path)) {
                continue;
            }
            let at = match into.sets.iter().position(|s| s.path.eq_ignore_ascii_case(&path)) {
                Some(at) => at,
                None => match doodad_mesh(&path, files) {
                    Some((mesh, effects)) => {
                        into.sets.push(DoodadSet { path: path.clone(), mesh: std::sync::Arc::new(mesh), placed: Vec::new(), effects });
                        into.sets.len() - 1
                    }
                    None => {
                        into.unread.push(path);
                        continue;
                    }
                },
            };
            let z = heights.as_ref().and_then(|h| h.top(x, y)).unwrap_or_else(|| {
                into.aloft += 1;
                0.0
            });
            into.sets[at].placed.push(crate::parsers::model::pose::mul(&doodad_matrix(doodad, [x, y, z]), to_world));
        }
    }

    /// The cells of each tile placed, and their meshes by path; notes the tiles that cannot be drawn.
    fn read_cells(&mut self, candidates: &[Candidate], placements: &[Placement], files: &Files, meshes: &mut Meshes, ground: Option<&str>) -> Cells {
        let mut uses = vec![0usize; candidates.len()];
        placements.iter().for_each(|p| uses[p.tile] += 1);
        let mut cells = HashMap::new();
        for (i, candidate) in candidates.iter().enumerate().filter(|(i, _)| uses[*i] > 0) {
            match cells_of(&candidate.header, files) {
                Ok(list) => {
                    cells.insert(i, list);
                    self.tiles.push((candidate.path.clone(), uses[i]));
                }
                Err(Unbuilt::Pieces(n)) => self.left_out.push(format!("{} is built from {n} pieces, which are not placed yet.", file_name(&candidate.path))),
                Err(Unbuilt::Unreadable(why)) => self.left_out.push(format!("{} cannot be drawn: {why}.", file_name(&candidate.path))),
            }
        }
        self.tiles.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut wanted: Vec<&CellRef> = cells.values().flatten().filter(|c| !meshes.contains_key(&c.key)).collect();
        wanted.sort_by(|a, b| a.key.cmp(&b.key));
        wanted.dedup_by(|a, b| a.key == b.key);
        let mut paths: Vec<String> = wanted.iter().map(|c| c.tgm.clone()).collect();
        paths.sort();
        paths.dedup();
        let mut bytes = (files.many)(&paths);
        // A tile one cell across often keeps that cell under the bare root name, and from version 15 every tile keeps all its cells there, laid out from its south-west corner.
        let bare: Vec<(usize, String)> = bytes.iter().enumerate().filter(|(_, b)| b.is_none()).filter_map(|(i, _)| Some((i, format!("{}.tgm", paths[i].strip_suffix("_c1r1.tgm")?)))).collect();
        let found = (files.many)(&bare.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>());
        let mut whole = std::collections::HashSet::new();
        for ((i, _), b) in bare.into_iter().zip(found) {
            if b.is_some() {
                whole.insert(paths[i].clone());
            }
            bytes[i] = b;
        }
        let models: HashMap<&str, crate::parsers::model::ModelFile> = paths.iter().zip(bytes).collect::<Vec<_>>().into_par_iter().filter_map(|(path, bytes)| Some((path.as_str(), crate::parsers::model::parse_model(path, &bytes?).ok()?))).collect();
        let read: Vec<(String, Option<std::sync::Arc<MeshData>>, bool)> = wanted
            .into_par_iter()
            .map(|c| {
                let whole = whole.contains(c.tgm.as_str());
                let mesh = models.get(c.tgm.as_str()).and_then(|model| match model {
                    crate::parsers::model::ModelFile::Tgm(tile) => crate::ui::mesh_preview::extract_tile(tile, c.cell, &|cell, shape| painted(&c.paint, cell, shape), ground),
                    other => crate::ui::mesh_preview::extract(other),
                });
                (c.key.clone(), mesh.map(std::sync::Arc::new), whole)
            })
            .collect();
        for (key, mesh, whole) in read {
            meshes.insert(key, mesh.map(|mesh| (mesh, whole)));
        }
        for c in cells.values_mut().flatten() {
            if let Some(Some((_, true))) = meshes.get(&c.key) {
                c.at = [0.0, 0.0];
            }
        }
        cells
    }
}

/// A decal atlas (`.atlas`): its material, its texture's size in pixels, and its pieces by name, each a square at a corner.
#[derive(Debug, Clone, PartialEq)]
pub struct Atlas {
    pub material: String,
    pub size: [f32; 2],
    pub pieces: Vec<(String, [f32; 3])>,
}

pub fn parse_atlas(text: &str) -> Option<Atlas> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.next().filter(|l| l.to_ascii_lowercase().starts_with("version"))?;
    let material = lines.next()?.trim_matches('"').to_string();
    let mut size = lines.next()?.split_whitespace().map(|v| v.parse::<f32>().ok());
    let size = [size.next()??, size.next()??];
    let pieces = lines
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            let name = words.next()?.to_string();
            let numbers: Vec<f32> = words.filter_map(|v| v.parse().ok()).collect();
            Some((name, [*numbers.first()?, *numbers.get(1)?, *numbers.get(2)?]))
        })
        .collect();
    Some(Atlas { material, size, pieces })
}

/// How a decal's material lays it: multiplying what is below rather than covering it, and taking the scene's light.
fn decal_blend(material: &str, files: &Files) -> (bool, bool) {
    let text = (files.one)(material).map(|b| crate::parsers::utils::decode_text_lossy(&b)).unwrap_or_default();
    let lower = text.to_ascii_lowercase();
    (lower.contains("forcemultiply"), !lower.contains("disablelighting"))
}

impl Hideout {
    /// The room's `.env` and its cubes, found through the game's tables or by the folder's name.
    fn light(&mut self, hash: Option<u16>, folder: &str, files: &Files) {
        let one = |p: &str| (files.one)(p);
        let name = folder.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        let Some(path) = crate::parsers::env::environment_path(hash, name, files.schema, &one) else {
            self.left_out.push("No environment (.env) was found for this room, so the preview's own lights stand in.".to_string());
            return;
        };
        match crate::ui::mesh_preview::lighting::Lighting::load(&crate::ui::links::normalize(&path), &one) {
            Some(lighting) => {
                if lighting.diffuse.is_none() || lighting.specular.is_none() {
                    self.left_out.push(format!("{} names cubes this view cannot read.", file_name(&lighting.path)));
                }
                self.lighting = Some(std::sync::Arc::new(lighting));
            }
            None => self.left_out.push(format!("{} cannot be read.", file_name(&path))),
        }
    }

    /// Lays each of the room's decals on the ground, a piece of its atlas picked by its tag.
    fn place_decals(&mut self, arm: &ArmFile, files: &Files, fill_rooms: &mut [FillBuilt]) {
        let mut decals = Decals::default();
        self.lay_decals(arm, files, &mut decals, &crate::parsers::model::pose::IDENTITY, &|_| true);
        for fill in fill_rooms.iter_mut() {
            let scratch = Hideout { ground: fill.ground.take(), ..Self::empty() };
            scratch.lay_decals(fill.arm, files, &mut decals, &fill.to_room, &|_| true);
            fill.ground = scratch.ground;
        }
        self.left_out.extend(decals.notes());
        self.decals = decals.laid;
    }

    /// Lays the room's decals on its ground, into `into`, carried by `to_world` into the world; those at a spot `keep`
    /// refuses are left to the room that holds it.
    pub(crate) fn lay_decals(&self, arm: &ArmFile, files: &Files, into: &mut Decals, to_world: &crate::parsers::model::pose::Mat4, keep: &dyn Fn([f32; 2]) -> bool) {
        if arm.decals.is_empty() {
            return;
        }
        let heights = self.ground.as_ref().map(Heights::new);
        for (i, decal) in arm.decals.iter().enumerate() {
            if !keep([decal.x, decal.y]) {
                continue;
            }
            let path = links::normalize(&decal.atlas_file);
            let atlas = into.atlases.entry(path.to_ascii_lowercase()).or_insert_with(|| {
                let atlas = parse_atlas(&crate::parsers::utils::decode_text_lossy(&(files.one)(&path)?))?;
                let (multiply, lit) = decal_blend(&atlas.material, files);
                Some((atlas, multiply, lit))
            });
            let Some((atlas, multiply, lit)) = atlas.as_ref() else {
                into.unread += 1;
                continue;
            };
            let pieces: Vec<&[f32; 3]> = atlas.pieces.iter().filter(|(name, _)| name.eq_ignore_ascii_case(&decal.tag)).map(|(_, p)| p).collect();
            let Some(&&[px, py, side]) = pieces.get(i.wrapping_mul(2654435761) % pieces.len().max(1)) else {
                into.untagged += 1;
                continue;
            };
            let uv = [px / atlas.size[0], py / atlas.size[1], (px + side) / atlas.size[0], (py + side) / atlas.size[1]];
            let z = heights.as_ref().and_then(|h| h.top(decal.x, decal.y)).unwrap_or(0.0);
            let to_world = crate::parsers::model::pose::mul(&decal_matrix(decal, z), to_world);
            into.laid.push(Decal { material: atlas.material.clone(), to_world, uv, multiply: *multiply, lit: *lit });
        }
    }
}

/// Decals laid so far, with each atlas read once and what could not be laid.
#[derive(Default)]
pub(crate) struct Decals {
    pub laid: Vec<Decal>,
    atlases: HashMap<String, Option<(Atlas, bool, bool)>>,
    unread: usize,
    untagged: usize,
}

impl Decals {
    pub fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.unread > 0 {
            notes.push(format!("{} name an atlas this view cannot read.", counted(self.unread, "decal")));
        }
        if self.untagged > 0 {
            notes.push(format!("{} name a piece their atlas does not have.", counted(self.untagged, "decal")));
        }
        notes
    }
}

/// How far, in world units, a decal reaches above and below the ground it lies on.
const DECAL_DEPTH: f32 = 40.0;

/// The box a decal is laid through, as rows acting on a point of the unit cube: across and along the ground by its scale,
/// turned by its rotation about the up axis, and `DECAL_DEPTH` up and down.
fn decal_matrix(decal: &crate::parsers::arm::Decal, z: f32) -> crate::parsers::model::pose::Mat4 {
    let half = decal.scale.abs().max(1.0) * 0.5;
    let (s, c) = decal.rotation.sin_cos();
    [[c * half, s * half, 0.0, 0.0], [-s * half, c * half, 0.0, 0.0], [0.0, 0.0, DECAL_DEPTH, 0.0], [decal.x, decal.y, z, 1.0]]
}

/// A doodad's model as the client builds it from its `.ao`, held still in its bind pose, and the effects it always plays.
fn doodad_mesh(path: &str, files: &Files) -> Option<(MeshData, Option<std::sync::Arc<DoodadEffects>>)> {
    let mut loader = |p: &str| (files.one)(p);
    let mut object = crate::ui::animated_object_viewer::AnimatedObject::load_carrying(path, None, &mut loader)?;
    let mesh = object.mesh.take()?;
    let mesh = match &object.skeleton {
        Some(skeleton) => mesh.frozen(&skeleton.skinning(&skeleton.bind)),
        None => mesh,
    };
    (mesh.triangle_count() > 0).then(|| (mesh, DoodadEffects::of(object).map(std::sync::Arc::new)))
}

/// Where a doodad stands on the ground, in world units from the room's south-west corner: the exact spot a newer room gives,
/// else the middle of its subtile.
fn doodad_spot(doodad: &crate::parsers::arm::Doodad) -> [f32; 2] {
    if let Some(&(x, y)) = doodad.float_pairs.as_ref().and_then(|p| p.first()) {
        return [x, y];
    }
    let subtile = TILE / crate::parsers::arm::SUBTILES_PER_TILE;
    [(doodad.x as f32 + 0.5) * subtile, (doodad.y as f32 + 0.5) * subtile]
}

/// The doodad's turn (the room's quaternion x, y, z, w, or its angle about the up axis in older rooms), its scale, then its spot.
fn doodad_matrix(doodad: &crate::parsers::arm::Doodad, at: [f32; 3]) -> crate::parsers::model::pose::Mat4 {
    let quaternion = match (doodad.trig1, doodad.trig2, doodad.trig3, doodad.trig4) {
        (Some(x), Some(y), Some(z), Some(w)) => [x, y, z, w],
        _ => [0.0; 4],
    };
    turn_matrix(quaternion, doodad.radians1, doodad.scale, at)
}

/// A turn given as a quaternion x, y, z, w (or, where that is empty, as an angle about the up axis), a scale, then a spot.
fn turn_matrix(quaternion: [f32; 4], radians: f32, scale: f32, at: [f32; 3]) -> crate::parsers::model::pose::Mat4 {
    let half = radians * 0.5;
    let q = if quaternion.iter().map(|v| v * v).sum::<f32>() > 1e-6 { quaternion } else { [0.0, 0.0, half.sin(), half.cos()] };
    let length = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    let [x, y, z, w] = q.map(|v| v / length);
    // The turn as it acts on a column vector; a point here is a row, so each row of the matrix is a column of the turn.
    let turn = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
        [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)],
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)],
    ];
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let row = |i: usize| [turn[0][i] * scale, turn[1][i] * scale, turn[2][i] * scale, 0.0];
    [row(0), row(1), row(2), [at[0], at[1], at[2], 1.0]]
}

/// Where a tile's own objects may be kept: the `.tmd` beside its mesh, and the one beside its `.tdt`.
fn tile_object_files(candidate: &Candidate, files: &Files) -> Vec<String> {
    use crate::parsers::text_formats::tgt::{parse, Section};
    let mut paths = Vec::new();
    if let [tgt] = candidate.header.tgts.as_slice() {
        let root = text_of(tgt, files).and_then(|t| parse(&t).ok()).map(|t| match t.section {
            Section::V1(v1) => v1.tile_mesh.strip_suffix(".tgm").unwrap_or(&v1.tile_mesh).to_string(),
            Section::V3(v3) => v3.tile_mesh_root,
        });
        paths.extend(root.map(|r| format!("{r}.tmd")));
    }
    if let Some(stem) = candidate.path.strip_suffix(".tdt").or_else(|| candidate.path.strip_suffix(".TDT")) {
        paths.push(format!("{stem}.tmd"));
    }
    paths
}

/// The model a tile object draws: its `.ao`'s, else its `.fmt`.
fn object_mesh(object: &crate::parsers::text_formats::tmd::TileObject, files: &Files) -> Option<(String, MeshData, Option<std::sync::Arc<DoodadEffects>>)> {
    if !object.ao.is_empty() {
        let path = links::normalize(&object.ao);
        return doodad_mesh(&path, files).map(|(m, e)| (path, m, e));
    }
    let path = links::normalize(&object.fmt);
    let model = (files.one)(&path).and_then(|b| crate::parsers::model::parse_model(&path, &b).ok())?;
    crate::ui::mesh_preview::extract(&model).filter(|m| m.triangle_count() > 0).map(|m| (path, m, None))
}

/// Where a tile's own object stands in the room the tile is placed in: turned with the tile, and lifted as the tile's
/// cells are, by how far its slot's corners stand above the tile's own (between them where they differ).
fn object_matrix(object: &crate::parsers::text_formats::tmd::TileObject, candidate: &Candidate, placement: &Placement, storey: f32) -> crate::parsers::model::pose::Mat4 {
    let subtile = TILE / crate::parsers::arm::SUBTILES_PER_TILE;
    let [w, h] = candidate.header.size;
    let (m, o) = placement.lie.transform(w as f32 * TILE, h as f32 * TILE);
    let [fw, fh] = placement.lie.size(candidate.header.size).map(|v| v as f32 * TILE);
    let own = placement.lie.corners(candidate.header.corners.map(i32::from));
    let c: [i32; 4] = std::array::from_fn(|k| placement.corners[k] - own[k]);
    let spot = object.spot.unwrap_or_else(|| object.subtile.map(|v| (v as f32 + 0.5) * subtile));
    let at = [m[0][0] * spot[0] + m[0][1] * spot[1] + o[0], m[1][0] * spot[0] + m[1][1] * spot[1] + o[1]];
    let (u, v) = ((at[0] / fw).clamp(0.0, 1.0), (at[1] / fh).clamp(0.0, 1.0));
    let lift = c[0] as f32 * (1.0 - u) * (1.0 - v) + c[1] as f32 * u * (1.0 - v) + c[2] as f32 * u * v + c[3] as f32 * (1.0 - u) * v;
    let turned = turn_matrix(object.turn, object.radians, object.scale, [spot[0], spot[1], object.height]);
    let tile = [[m[0][0], m[1][0], 0.0, 0.0], [m[0][1], m[1][1], 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [o[0] + placement.at[0] as f32 * TILE, o[1] + placement.at[1] as f32 * TILE, -lift * storey, 1.0]];
    crate::parsers::model::pose::mul(&turned, &tile)
}

/// Each tile's own objects read once, and the models they draw, as doodads.
#[derive(Default)]
struct TileObjects {
    by_tile: HashMap<String, std::sync::Arc<Vec<crate::parsers::text_formats::tmd::TileObject>>>,
    doodads: Doodads,
}

impl TileObjects {
    /// Stands each placed tile's own objects where the tile lies, at the storey its slot lifts it to, carried by `to_world`.
    fn stand(&mut self, candidates: &[Candidate], placements: &[Placement], files: &Files, to_world: &crate::parsers::model::pose::Mat4, storey: f32) {
        // The tiles not yet read, their `.tmd` files fetched together.
        let mut new: Vec<usize> = placements.iter().map(|p| p.tile).filter(|&t| !self.by_tile.contains_key(&candidates[t].path.to_ascii_lowercase())).collect();
        new.sort_unstable();
        new.dedup();
        let wanted: Vec<(usize, Vec<String>)> = new.into_iter().map(|t| (t, tile_object_files(&candidates[t], files))).collect();
        let paths: Vec<String> = wanted.iter().flat_map(|(_, p)| p.iter().cloned()).collect();
        let mut read = (files.many)(&paths).into_iter();
        for (tile, paths) in wanted {
            let objects = paths
                .iter()
                .filter_map(|_| read.next().flatten())
                .filter_map(|b| crate::parsers::text_formats::tmd::parse(&crate::parsers::utils::decode_text_lossy(&b)).ok())
                .flat_map(|f| f.objects)
                .collect();
            self.by_tile.insert(candidates[tile].path.to_ascii_lowercase(), std::sync::Arc::new(objects));
        }
        for placement in placements {
            let candidate = &candidates[placement.tile];
            let objects = self.by_tile[&candidate.path.to_ascii_lowercase()].clone();
            if objects.is_empty() {
                continue;
            }
            // An object of an invisible kind (a walking blocker, say) is not drawn by the game either.
            for object in objects.iter().filter(|o| !o.stub.to_ascii_lowercase().contains("invisible")) {
                let key = if object.ao.is_empty() { &object.fmt } else { &object.ao };
                let path = links::normalize(key);
                if path.is_empty() || self.doodads.unread.iter().any(|p| p.eq_ignore_ascii_case(&path)) {
                    continue;
                }
                let set = match self.doodads.sets.iter().position(|s| s.path.eq_ignore_ascii_case(&path)) {
                    Some(set) => set,
                    None => match object_mesh(object, files) {
                        Some((path, mesh, effects)) => {
                            self.doodads.sets.push(DoodadSet { path, mesh: std::sync::Arc::new(mesh), placed: Vec::new(), effects });
                            self.doodads.sets.len() - 1
                        }
                        None => {
                            self.doodads.unread.push(path);
                            continue;
                        }
                    },
                };
                let placed = crate::parsers::model::pose::mul(&object_matrix(object, candidate, placement, storey), to_world);
                self.doodads.sets[set].placed.push(placed);
            }
        }
    }

    /// The models stood, to join the rooms' doodads, and what could not be.
    fn into_parts(self) -> (Vec<DoodadSet>, Vec<String>) {
        let notes = self.doodads.notes("the tiles' own");
        (self.doodads.sets, notes)
    }
}

/// The ground's triangles by the tile they lie over, to find the ground's height under a point.
struct Heights<'a> {
    mesh: &'a MeshData,
    cells: HashMap<(i32, i32), Vec<usize>>,
}

impl<'a> Heights<'a> {
    fn new(mesh: &'a MeshData) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for tri in 0..mesh.triangle_count() {
            let corners = [0, 1, 2].map(|k| mesh.positions[mesh.indices[tri * 3 + k] as usize]);
            let cell = |v: f32| (v / TILE).floor() as i32;
            let (x0, x1) = (corners.iter().map(|p| cell(p[0])).min().unwrap_or(0), corners.iter().map(|p| cell(p[0])).max().unwrap_or(0));
            let (y0, y1) = (corners.iter().map(|p| cell(p[1])).min().unwrap_or(0), corners.iter().map(|p| cell(p[1])).max().unwrap_or(0));
            for cx in x0..=x1.min(x0 + 4) {
                for cy in y0..=y1.min(y0 + 4) {
                    cells.entry((cx, cy)).or_default().push(tri);
                }
            }
        }
        Self { mesh, cells }
    }

    /// The highest ground over (x, y): the least z, as up is -z.
    fn top(&self, x: f32, y: f32) -> Option<f32> {
        let tris = self.cells.get(&((x / TILE).floor() as i32, (y / TILE).floor() as i32))?;
        tris.iter()
            .filter_map(|&tri| {
                let [a, b, c] = [0, 1, 2].map(|k| self.mesh.positions[self.mesh.indices[tri * 3 + k] as usize]);
                let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
                if det.abs() < 1e-6 {
                    return None;
                }
                let u = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / det;
                let v = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / det;
                let w = 1.0 - u - v;
                (u >= -1e-4 && v >= -1e-4 && w >= -1e-4).then(|| u * a[2] + v * b[2] + w * c[2])
            })
            .min_by(f32::total_cmp)
    }
}

/// World units per unit of a `master.tsi`'s `StoreyHeight`, a thirty-second of a tile: tiles model a storey of their own
/// corners as 125 units in the woods (`StoreyHeight` 16), 250 on the bluff (32) and 156 for two in Aggorat (10).
const STOREY_UNIT: f32 = TILE / 32.0;

/// One cell laid: its placement, the name its copies are drawn under, its mesh, and the turn and shift into the room.
type Part = (usize, String, std::sync::Arc<MeshData>, Turn, [f32; 3]);

/// Tile cells lifted onto the slope their slot's corners stand at, by the cell and the slope.
type Bent = HashMap<String, std::sync::Arc<MeshData>>;

/// Each cell of each placement with the turn and offset that put it in the room, by placement, and the name its copies
/// are drawn under. The ground stands at its slot's storeys, `storey` world units each, up being -z: a slot whose corners
/// stand alike is lifted whole, and the cells of one between storeys are bent onto the slope between its corners.
fn lay(candidates: &[Candidate], placements: &[Placement], cells: &Cells, meshes: &Meshes, bent: &mut Bent, storey: f32) -> Vec<Part> {
    let mut parts = Vec::new();
    for (n, placement) in placements.iter().enumerate() {
        let size = candidates[placement.tile].header.size;
        let [w, h] = size;
        let (m, o) = placement.lie.transform(w as f32 * TILE, h as f32 * TILE);
        let [fw, fh] = placement.lie.size(size).map(|v| v as f32 * TILE);
        // A tile models its own corners' storeys; it is lifted by how far its slot's stand above them.
        let own = placement.lie.corners(candidates[placement.tile].header.corners.map(i32::from));
        let c: [i32; 4] = std::array::from_fn(|k| placement.corners[k] - own[k]);
        let low = *c.iter().min().unwrap_or(&0);
        let level = storey == 0.0 || c.iter().all(|&v| v == low);
        for CellRef { key: path, at: [x, y], .. } in cells.get(&placement.tile).into_iter().flatten() {
            let Some(Some((mesh, _))) = meshes.get(path) else { continue };
            let at = [m[0][0] * x + m[0][1] * y + o[0], m[1][0] * x + m[1][1] * y + o[1]];
            let (name, mesh) = if level {
                (path.clone(), mesh.clone())
            } else {
                let name = format!("{path}|{m:?}|{at:?}|{fw}x{fh}|{:?}", c.map(|v| v - low));
                let mesh = bent
                    .entry(name.clone())
                    .or_insert_with(|| {
                        std::sync::Arc::new(crate::ui::mesh_preview::lifted(mesh, |p| {
                            let u = ((m[0][0] * p[0] + m[0][1] * p[1] + at[0]) / fw).clamp(0.0, 1.0);
                            let v = ((m[1][0] * p[0] + m[1][1] * p[1] + at[1]) / fh).clamp(0.0, 1.0);
                            let height = c[0] as f32 * (1.0 - u) * (1.0 - v) + c[1] as f32 * u * (1.0 - v) + c[2] as f32 * u * v + c[3] as f32 * (1.0 - u) * v;
                            -(height - low as f32) * storey
                        }))
                    })
                    .clone();
                (name, mesh)
            };
            parts.push((n, name, mesh, m, [placement.at[0] as f32 * TILE + at[0], placement.at[1] as f32 * TILE + at[1], -(low as f32) * storey]));
        }
    }
    parts
}

/// An edge type by its file name, so a room and a tile that spell its folder differently still meet.
fn edge_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase()
}

fn edges_meet(a: &str, b: &str) -> bool {
    a == b || a == "wildcard.et" || b == "wildcard.et"
}

enum Unbuilt {
    Pieces(usize),
    Unreadable(String),
}

/// The `.tgm` cells of a tile drawn from one `.tgt`; the cell in column c and row r (both from 1) sits c - 1 tiles east and r tiles south of its north-west corner.
fn cells_of(header: &TdtHeader, files: &Files) -> Result<Vec<CellRef>, Unbuilt> {
    use crate::parsers::text_formats::tgt::{parse, Section};
    let [tgt] = header.tgts.as_slice() else {
        return Err(if header.tgts.is_empty() { Unbuilt::Unreadable("it names no graphics".into()) } else { Unbuilt::Pieces(header.tgts.len()) });
    };
    let text = (files.one)(tgt).map(|b| crate::parsers::utils::decode_text_lossy(&b)).ok_or_else(|| Unbuilt::Unreadable(format!("{tgt} is not in the index")))?;
    let cell = |tgm: String, at: [f32; 2], cell: usize, paint: &std::sync::Arc<Paint>| CellRef { key: format!("{tgm}|{tgt}"), tgm, at, cell, paint: paint.clone() };
    match parse(&text).map_err(|e| Unbuilt::Unreadable(format!("{tgt} cannot be read: {e}")))?.section {
        Section::V1(v1) => {
            let paint = std::sync::Arc::new(vec![v1.normal_materials.iter().map(|m| (links::normalize(&m.mat_file), m.uint.max(1))).collect()]);
            Ok(vec![cell(v1.tile_mesh, [0.0, 0.0], 0, &paint)])
        }
        Section::V3(v3) => {
            let [w, h] = v3.size;
            // Each cell's runs index the tile's materials; the rows run from the south-west, as a whole tile's cells do.
            let paint: Paint = v3
                .subtile_material_indices
                .iter()
                .flatten()
                .flatten()
                .map(|runs| runs.iter().filter_map(|r| Some((links::normalize(v3.normal_materials.get(r.uint1 as usize)?), r.uint2))).collect())
                .collect();
            let paint = std::sync::Arc::new(paint);
            Ok((1..=h).flat_map(|r| (1..=w).map(move |c| (c, r))).map(|(c, r)| cell(format!("{}_c{c}r{r}.tgm", v3.tile_mesh_root), [(c - 1) as f32 * TILE, (h - r) as f32 * TILE], ((h - r) * w + c - 1) as usize, &paint)).collect())
        }
    }
}

/// The south-west corner of a slot's footprint; the grid lists a slot at the corner its `origin` names.
fn corner(col: usize, row: usize, k: &SlotK) -> [i64; 2] {
    let (w, h) = (k.width as i64 - 1, k.height as i64 - 1);
    let (east, north) = match k.origin {
        Direction::NE => (true, true),
        Direction::SE => (true, false),
        Direction::NW => (false, true),
        _ => (false, false),
    };
    [col as i64 - if east { w } else { 0 }, row as i64 - if north { h } else { 0 }]
}

/// One of several tiles the slot may take, by weight, the same for a slot every time.
fn pick(fits: &[usize], candidates: &[Candidate], col: usize, row: usize) -> usize {
    let total: u64 = fits.iter().map(|&i| candidates[i].weight as u64).sum();
    let mut roll = ((col as u64).wrapping_mul(73_856_093) ^ (row as u64).wrapping_mul(19_349_663)) % total.max(1);
    for &i in fits {
        let weight = candidates[i].weight as u64;
        if roll < weight {
            return i;
        }
        roll -= weight;
    }
    fits[0]
}

fn beside(folder: &str, file: &str) -> String {
    if file.contains('/') { file.to_string() } else { format!("{folder}{file}") }
}

fn counted(n: usize, thing: &str) -> String {
    format!("{n} {thing}{}", if n == 1 { "" } else { "s" })
}

fn file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

pub struct HideoutViewer;

impl HideoutViewer {
    /// The ground in the 3D preview beside what was placed and left out; returns a clicked file.
    #[allow(clippy::too_many_arguments)]
    pub fn show(ui: &mut egui::Ui, id: u64, hideout: &Hideout, play: &mut ScenePlay, preview: &mut MeshPreviewState, materials: &crate::ui::mesh_preview::Materials, wanted: &mut Vec<String>) -> Option<String> {
        let mut opened = None;
        egui::Panel::left(egui::Id::unique(("hideout_details", id))).resizable(true).default_size(300.0).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(("hideout_details_scroll", id)).show(ui, |ui| Self::details(ui, id, hideout, play, &mut opened));
        });
        match &hideout.ground {
            Some(ground) => {
                let placed: Vec<Placed> = hideout.ground_sets.iter().chain(&hideout.doodads).map(|d| Placed { mesh: &d.mesh, at: &d.placed }).collect();
                let effects = play.shown(ui, hideout.effects.as_ref());
                MeshPreview::show_placed(ui, id, ground, &placed, effects.as_ref(), &crate::ui::mesh_preview::Room { decals: &hideout.decals, lighting: hideout.lighting.as_ref() }, preview, materials, wanted)
            }
            None => {
                ui.add_space(8.0);
                ui.label(RichText::new("Nothing to draw.").weak());
            }
        }
        opened
    }

    fn details(ui: &mut egui::Ui, id: u64, hideout: &Hideout, play: &mut ScenePlay, opened: &mut Option<String>) {
        ui.strong(&hideout.name);
        if let Some(effects) = &hideout.effects {
            let playing = effects.effects.emitters.len() + effects.effects.trails.len();
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut play.on, "Effects").on_hover_text("Play the effects the doodads always run, every copy at its place. Only the graphics card draws them");
                if play.on {
                    ui.label(RichText::new(format!("{} particles", play.particles())).weak());
                }
            });
            let mut line = format!("{} emitters and trails on {} copies of {} models", playing, effects.copies, effects.models);
            if effects.still > 0 {
                line.push_str(&format!("; {} more copies left still", effects.still));
            }
            ui.label(RichText::new(line).weak().small());
        }
        if let Some(room) = &hideout.room {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Room").weak());
                links::labelled_link(ui, &file_name(room), room, opened);
            });
        }
        for path in &hideout.graphics {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Graphics").weak());
                links::labelled_link(ui, &file_name(path), path, opened);
            });
        }
        ui.add_space(6.0);
        if !hideout.rooms.is_empty() {
            let cells: usize = hideout.rooms.iter().map(|(_, n)| n).sum();
            egui::CollapsingHeader::new(format!("{} in {}", counted(hideout.rooms.len(), "room"), counted(cells, "place"))).id_salt(("level_rooms", id)).default_open(false).show(ui, |ui| {
                for (path, uses) in &hideout.rooms {
                    ui.horizontal(|ui| {
                        ui.add_sized([32.0, 16.0], egui::Label::new(RichText::new(format!("{uses}×")).weak().small()));
                        links::labelled_link(ui, &file_name(path), path, opened);
                    });
                }
            });
        }
        if hideout.room.is_some() {
            let placed: usize = hideout.tiles.iter().map(|(_, n)| n).sum();
            egui::CollapsingHeader::new(format!("{} in {}", counted(hideout.tiles.len(), "tile"), counted(placed, "slot"))).id_salt(("hideout_tiles", id)).default_open(hideout.tiles.len() <= 8).show(ui, |ui| {
                for (path, uses) in &hideout.tiles {
                    ui.horizontal(|ui| {
                        ui.add_sized([32.0, 16.0], egui::Label::new(RichText::new(format!("{uses}×")).weak().small()));
                        links::labelled_link(ui, &file_name(path), path, opened);
                    });
                }
            });
        }
        if !hideout.doodads.is_empty() {
            let copies: usize = hideout.doodads.iter().map(|d| d.placed.len()).sum();
            let title = format!("{} of {}", counted(copies, "doodad"), counted(hideout.doodads.len(), "model"));
            egui::CollapsingHeader::new(title).id_salt(("hideout_doodads", id)).default_open(false).show(ui, |ui| {
                for doodad in &hideout.doodads {
                    ui.horizontal(|ui| {
                        ui.add_sized([32.0, 16.0], egui::Label::new(RichText::new(format!("{}×", doodad.placed.len())).weak().small()));
                        links::labelled_link(ui, &file_name(&doodad.path), &doodad.path, opened);
                    });
                }
            });
        }
        if !hideout.left_out.is_empty() {
            ui.add_space(6.0);
            egui::CollapsingHeader::new(RichText::new(format!("Left out ({})", hideout.left_out.len())).strong()).id_salt(("hideout_left_out", id)).default_open(hideout.left_out.len() <= 8).show(ui, |ui| {
                for line in &hideout.left_out {
                    ui.label(RichText::new(line).small().color(Color32::from_rgb(245, 158, 11)));
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parsers::arm::{Corner, Edge};

    fn slot(width: u32, height: u32, origin: Direction) -> SlotK {
        let edge = |direction| Edge { direction, edge: None, exit: 0, virtual_exit: 0 };
        let corner = |direction| Corner { direction, ground: None, height: 0 };
        SlotK {
            width,
            height,
            edges: [edge(Direction::S), edge(Direction::E), edge(Direction::N), edge(Direction::W)],
            corners: [corner(Direction::SW), corner(Direction::SE), corner(Direction::NE), corner(Direction::NW)],
            slot_tag: None,
            origin,
        }
    }

    #[test]
    fn a_slot_is_listed_at_the_corner_its_origin_names() {
        assert_eq!(corner(2, 2, &slot(39, 33, Direction::SW)), [2, 2]);
        assert_eq!(corner(1, 1, &slot(3, 3, Direction::NE)), [-1, -1]);
        assert_eq!(corner(41, 1, &slot(3, 3, Direction::NW)), [41, -1]);
        assert_eq!(corner(1, 2, &slot(3, 3, Direction::SE)), [-1, 2]);
    }

    #[test]
    fn a_tile_turns_so_its_own_storeys_rise_as_its_slot_does() {
        // A ledge tile rising to the north, in a slot rising to the east: only a quarter turn one way fits its corners.
        let ledge = Candidate { path: String::new(), header: TdtHeader { version: 14, tgts: Vec::new(), tag: String::new(), size: [3, 3], edges: Default::default(), base: None, corners: [0, 0, 1, 1] }, weight: 1 };
        let mut k = slot(3, 3, Direction::SW);
        for (corner, height) in k.corners.iter_mut().zip([0, 1, 1, 0]) {
            corner.height = height;
        }
        let arm = ArmFile { grid: vec![vec![Slot::K(k)]], ..Default::default() };
        for _ in 0..4 {
            let placed = Hideout::empty().place(&arm, std::slice::from_ref(&ledge));
            let [one] = placed.as_slice() else { panic!("{} placed", placed.len()) };
            assert_eq!(one.lie.corners(ledge.header.corners.map(i32::from)), [0, 1, 1, 0], "{:?}", one.lie);
        }
    }

    #[test]
    fn a_random_pick_follows_the_weights_and_stays_put() {
        let tile = |weight| Candidate { path: String::new(), header: TdtHeader { version: 14, tgts: Vec::new(), tag: String::new(), size: [3, 3], edges: Default::default(), base: None, corners: [0; 4] }, weight };
        let candidates = [tile(1), tile(0), tile(3)];
        let fits = [0, 2];
        let picks: Vec<usize> = (0..400).map(|i| pick(&fits, &candidates, i % 20, i / 20)).collect();
        let heavy = picks.iter().filter(|&&p| p == 2).count();
        assert!(heavy > 200 && heavy < 400, "{heavy}");
        assert_eq!(pick(&fits, &candidates, 5, 7), pick(&fits, &candidates, 5, 7));
    }

    #[test]
    fn a_tile_lies_with_each_edge_where_its_turn_says() {
        let (w, h) = (3.0 * TILE, 2.0 * TILE);
        // The middle of the tile's south, east, north and west edges.
        let middles = [[w / 2.0, 0.0], [w, h / 2.0], [w / 2.0, h], [0.0, h / 2.0]];
        for lie in Lie::ALL {
            let (m, o) = lie.transform(w, h);
            let [across, up] = lie.size([3, 2]).map(|n| n as f32 * TILE);
            let side = |[x, y]: [f32; 2]| {
                let p = [m[0][0] * x + m[0][1] * y + o[0], m[1][0] * x + m[1][1] * y + o[1]];
                [p[1].abs() < 0.01, (p[0] - across).abs() < 0.01, (p[1] - up).abs() < 0.01, p[0].abs() < 0.01].iter().position(|on| *on).unwrap()
            };
            let faces = lie.edges(["s", "e", "n", "w"]);
            for (edge, middle) in ["s", "e", "n", "w"].into_iter().zip(middles) {
                assert_eq!(faces[side(middle)], edge, "{lie:?}");
            }
            assert_eq!(m[0][0] * m[1][1] - m[0][1] * m[1][0] < 0.0, lie.mirrored, "{lie:?}");
        }
    }

    fn doodad(radians: f32, quaternion: Option<[f32; 4]>, scale: f32) -> crate::parsers::arm::Doodad {
        let mut d = crate::parsers::arm::Doodad::default();
        d.radians1 = radians;
        d.scale = scale;
        if let Some([x, y, z, w]) = quaternion {
            (d.trig1, d.trig2, d.trig3, d.trig4) = (Some(x), Some(y), Some(z), Some(w));
        }
        d
    }

    fn apply(m: &crate::parsers::model::pose::Mat4, p: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| p[0] * m[0][i] + p[1] * m[1][i] + p[2] * m[2][i] + m[3][i])
    }

    #[test]
    fn an_atlas_names_its_material_size_and_pieces() {
        let atlas = parse_atlas("version 2\n\"Art/grunge.mat\"\n512 256\nslime_large 8 0 313\nslime_small 344 0 159\n").unwrap();
        assert_eq!((atlas.material.as_str(), atlas.size), ("Art/grunge.mat", [512.0, 256.0]));
        assert_eq!(atlas.pieces[1], ("slime_small".to_string(), [344.0, 0.0, 159.0]));
    }

    #[test]
    fn a_doodad_turns_about_up_scales_and_stands_at_its_spot() {
        let half = std::f32::consts::FRAC_PI_4;
        for d in [doodad(std::f32::consts::FRAC_PI_2, None, 2.0), doodad(0.0, Some([0.0, 0.0, half.sin(), half.cos()]), 2.0)] {
            let p = apply(&doodad_matrix(&d, [100.0, 200.0, -5.0]), [1.0, 0.0, 0.0]);
            assert!((p[0] - 100.0).abs() < 1e-4 && (p[1] - 202.0).abs() < 1e-4 && (p[2] + 5.0).abs() < 1e-4, "{p:?}");
        }
    }

    #[test]
    fn the_ground_is_found_under_a_point_and_the_highest_wins() {
        let mut ground = crate::ui::mesh_preview::empty();
        ground.positions = vec![[0.0, 0.0, -10.0], [500.0, 0.0, -10.0], [0.0, 500.0, -10.0], [0.0, 0.0, -40.0], [500.0, 0.0, -40.0], [0.0, 500.0, -40.0]];
        ground.indices = vec![0, 1, 2, 3, 4, 5];
        let heights = Heights::new(&ground);
        assert_eq!(heights.top(100.0, 100.0), Some(-40.0));
        assert_eq!(heights.top(400.0, 400.0), None);
    }

    #[test]
    fn a_tile_object_turns_and_rises_with_its_tile() {
        let object = crate::parsers::text_formats::tmd::TileObject { subtile: [0, 0], spot: Some([50.0, 100.0]), height: -10.0, radians: 0.0, turn: [0.0, 0.0, 0.0, 1.0], flag: false, scale: 1.0, ao: String::new(), name: String::new(), fmt: String::new(), stub: String::new() };
        let header = TdtHeader { version: 15, tgts: Vec::new(), tag: String::new(), size: [2, 1], edges: Default::default(), base: None, corners: [0; 4] };
        let candidate = Candidate { path: String::new(), header, weight: 1 };
        // Unturned at (3, 4) on a slot a storey up: it keeps its spot in the tile, carried to the slot and lifted.
        let flat = Placement { tile: 0, at: [3, 4], lie: Lie::default(), corners: [1; 4] };
        let m = object_matrix(&object, &candidate, &flat, 100.0);
        assert_eq!(m[3], [3.0 * TILE + 50.0, 4.0 * TILE + 100.0, -10.0 - 100.0, 1.0]);
        // A quarter turn clockwise takes the tile's south edge to its west: the spot 50 east and 100 north lands 100 east
        // and 50 north of the 1 by 2 footprint's south-west corner once turned, as a cell's corner does.
        let turned = Placement { tile: 0, at: [0, 0], lie: Lie { mirrored: false, turns: 1 }, corners: [0; 4] };
        let (t, o) = turned.lie.transform(2.0 * TILE, TILE);
        let expect = [t[0][0] * 50.0 + t[0][1] * 100.0 + o[0], t[1][0] * 50.0 + t[1][1] * 100.0 + o[1]];
        let m = object_matrix(&object, &candidate, &turned, 100.0);
        assert!((m[3][0] - expect[0]).abs() < 1e-3 && (m[3][1] - expect[1]).abs() < 1e-3);
        assert!((0.0..=TILE).contains(&m[3][0]) && (0.0..=2.0 * TILE).contains(&m[3][1]));
        // Its own axes turn with the tile.
        assert!((m[0][0] - t[0][0]).abs() < 1e-6 && (m[0][1] - t[1][0]).abs() < 1e-6);
    }

    /// `cargo test --release hideouts_real_data -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn hideouts_real_data() {
        let (reader, steam, index) = crate::parsers::real_install();
        let one = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let many = |paths: &[String]| crate::bundles::extract::extract_many(paths, &index, reader.as_ref(), steam.as_ref());
        let schema: Option<crate::dat::schema::Schema> = std::fs::read_to_string(crate::settings::AppSettings::get_app_data_dir().join("schema.min.json")).ok().and_then(|t| serde_json::from_str(&t).ok());
        let files = Files { one: &one, many: &many, schema: schema.as_ref() };
        let mut paths: Vec<String> = index.files.values().map(|f| f.path.clone()).filter(|p| p.ends_with(".hideout")).collect();
        paths.sort();
        let (mut drawn, mut triangles, mut doodads, mut decals) = (0, 0, 0, 0);
        let (mut widths, mut turns, mut multiplying, mut lit) = (Vec::new(), Vec::new(), 0, 0);
        let (mut lit_rooms, mut cubes) = (0, 0);
        for path in &paths {
            let started = std::time::Instant::now();
            let hideout = Hideout::load(path, &files);
            let tris = hideout.ground.as_ref().map_or(0, |g| g.triangle_count());
            if tris > 0 {
                drawn += 1;
                triangles += tris;
                let ground = hideout.ground.as_ref().unwrap();
                assert!(ground.positions.iter().all(|p| p.iter().all(|v| v.is_finite())));
            }
            let slots: usize = hideout.tiles.iter().map(|(_, n)| n).sum();
            let copies: usize = hideout.doodads.iter().map(|d| d.placed.len()).sum();
            for doodad in &hideout.doodads {
                assert!(doodad.placed.iter().flatten().flatten().all(|v| v.is_finite()), "{}", doodad.path);
            }
            doodads += copies;
            decals += hideout.decals.len();
            if let Some(lighting) = &hideout.lighting {
                lit_rooms += 1;
                cubes += (lighting.diffuse.is_some() && lighting.specular.is_some()) as usize;
                let env = &lighting.env;
                println!("    {} light {:?} phi {:.2} theta {:.2} env {:.2} exposure {:.2}", lighting.path, env.light, env.phi, env.theta, env.env_brightness, env.exposure);
            }
            for decal in &hideout.decals {
                assert!(decal.to_world.iter().flatten().all(|v| v.is_finite()), "{}", decal.material);
                let [x, y, ..] = decal.to_world[0];
                widths.push(2.0 * x.hypot(y));
                turns.push(y.atan2(x));
                multiplying += decal.multiply as usize;
                lit += decal.lit as usize;
            }
            println!(
                "{:<34} {:>4} slots {:>9} tris {:>4} doodads of {:>3} models {:>4} decals {:>6} ms  {}",
                hideout.name,
                slots,
                tris,
                copies,
                hideout.doodads.len(),
                hideout.decals.len(),
                started.elapsed().as_millis(),
                hideout.left_out.join(" ")
            );
        }
        println!("{} of {} hideouts draw ground, {} triangles, {} doodads and {} decals in all", drawn, paths.len(), triangles, doodads, decals);
        let spread = |values: &mut Vec<f32>| {
            values.sort_by(f32::total_cmp);
            let at = |q: f32| values.get(((values.len() as f32 - 1.0) * q) as usize).copied().unwrap_or(f32::NAN);
            format!("least {:.2}, quartiles {:.2} {:.2} {:.2}, most {:.2}", at(0.0), at(0.25), at(0.5), at(0.75), at(1.0))
        };
        println!("decal widths: {}", spread(&mut widths));
        println!("decal turns: {}", spread(&mut turns));
        println!("{} decals multiply, {} take the light", multiplying, lit);
        println!("{} of {} hideouts have an environment, {} with both cubes", lit_rooms, paths.len(), cubes);
        assert!(drawn * 10 >= paths.len() * 9, "{drawn} of {}", paths.len());
    }

    /// How many particles a real scene's doodads would keep alive and what working them out would cost: each doodad
    /// model with effects once, its effects that always run simulated at a few moments, then counted once a copy.
    /// `SCENES="a.hideout;b.dgr"` picks the scenes.
    #[test]
    #[ignore = "needs the game files"]
    fn scene_effects_census() {
        use crate::ui::effects::pool::Pool;
        use crate::ui::effects::sim::{self, Clock, Poses};
        let (reader, steam, index) = crate::parsers::real_install();
        let one = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let many = |paths: &[String]| crate::bundles::extract::extract_many(paths, &index, reader.as_ref(), steam.as_ref());
        let schema: Option<crate::dat::schema::Schema> = std::fs::read_to_string(crate::settings::AppSettings::get_app_data_dir().join("schema.min.json")).ok().and_then(|t| serde_json::from_str(&t).ok());
        let files = Files { one: &one, many: &many, schema: schema.as_ref() };
        let scenes: Vec<String> = std::env::var("SCENES").map(|v| v.split(';').map(str::to_string).collect()).unwrap_or_else(|_| {
            ["metadata/terrain/hideouts/beaconofsalvation/decoration.hideout", "metadata/terrain/gallows/act1/1_11/graphs/huntinggroundse_n.dgr"].map(str::to_string).to_vec()
        });
        for path in &scenes {
            let started = std::time::Instant::now();
            let scene = if path.ends_with(".dgr") { Hideout::level(path, &files) } else { Hideout::load(path, &files) };
            println!("\n{path}: built in {:.1}s, {} doodad models in {} copies", started.elapsed().as_secs_f32(), scene.doodads.len(), scene.doodads.iter().map(|d| d.placed.len()).sum::<usize>());
            let mut mention = 0;
            for set in &scene.doodads {
                let text = |p: &str| one(&p.to_ascii_lowercase()).map(|b| crate::parsers::utils::decode_text_lossy(&b).to_string()).unwrap_or_default();
                let ao = text(&set.path);
                let aoc = text(&format!("{}c", set.path));
                let both = format!("{ao}{aoc}");
                let low = both.to_ascii_lowercase();
                if low.contains(".pet") || low.contains(".epk") || low.contains("particleeffects") || low.contains(".trl") {
                    mention += 1;
                    let skeleton = low.contains(".ast");
                    let line = low.lines().find(|l| l.contains(".pet") || l.contains(".epk") || l.contains(".trl")).unwrap_or("").trim().chars().take(140).collect::<String>();
                    println!("    mentions effects ({} copies, skeleton {skeleton}): {}  {line}", set.placed.len(), set.path);
                }
                if let Some(model) = &set.effects {
                    let e = &model.effects;
                    println!("    plays {} emitters, {} trails on {} copies: {}", e.emitters.len(), e.trails.len(), set.placed.len(), set.path);
                }
            }
            println!("  {mention} doodad models mention effects in their .ao or .aoc");
            let Some(effects) = &scene.effects else {
                println!("  no doodad plays effects");
                continue;
            };
            println!("  {} models play effects on {} copies ({} left still): {} emitters, {} trails, {} bones", effects.models, effects.copies, effects.still, effects.effects.emitters.len(), effects.effects.trails.len(), effects.skeleton.len());
            // Ten seconds in, at sixty frames a second for a second, as the viewer would.
            let mut poses = Poses::default();
            let mut pool = Pool::new(&effects.effects);
            let (mut most, mut kept_most, mut spent) = (0, 0, Vec::new());
            for step in 0..60 {
                let clock = Clock { clip: None, length: 0.0, looping: false, now: 10.0 + step as f64 / 60.0 };
                let t = std::time::Instant::now();
                let left = sim::frame_without(&effects.effects, &effects.skeleton, &clock, &mut poses, &pool.kept);
                let frame = pool.update(&effects.effects, &effects.skeleton, &clock, &mut poses);
                spent.push(t.elapsed().as_secs_f64() * 1000.0);
                let kept: usize = frame.runs.iter().map(|r| r.count).sum();
                most = most.max(left.particles + kept);
                kept_most = kept_most.max(kept);
            }
            let first = spent[0];
            spent.remove(0);
            spent.sort_by(f64::total_cmp);
            println!("  {most} particles at most ({kept_most} on the card); the processor's frame: {:.2} ms (median), {:.2} ms (worst), {first:.1} ms to start", spent[spent.len() / 2], spent[spent.len() - 1]);
        }
    }

    /// How many of the game's terrain objects carry effects, and how many of those have no skeleton to hang them on.
    #[test]
    #[ignore = "needs the game files"]
    fn terrain_objects_with_effects() {
        let (reader, steam, index) = crate::parsers::real_install();
        let one = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let mut all: Vec<String> = index.files.values().map(|f| f.path.clone()).filter(|p| (p.starts_with("metadata/terrain/") || p.starts_with("metadata/effects/environment/")) && p.ends_with(".ao")).collect();
        all.sort();
        // Every `SCAN_STEP`th object (25 unless set): reading them all takes most of an hour.
        let step = std::env::var("SCAN_STEP").ok().and_then(|v| v.parse().ok()).unwrap_or(25);
        println!("{} terrain objects, reading every {step}th", all.len());
        let (mut with, mut without_skeleton, mut skipped) = (0, 0, 0);
        let mut examples = Vec::new();
        for path in all.iter().step_by(step) {
            let Some(bytes) = one(path) else { skipped += 1; continue };
            let ao = crate::parsers::utils::decode_text_lossy(&bytes).to_ascii_lowercase();
            let aoc = one(&format!("{path}c")).map(|b| crate::parsers::utils::decode_text_lossy(&b).to_ascii_lowercase()).unwrap_or_default();
            let text = format!("{ao}{aoc}");
            if !(text.contains(".pet") || text.contains(".epk") || text.contains(".trl")) {
                continue;
            }
            with += 1;
            if !text.contains(".ast") {
                without_skeleton += 1;
                if examples.len() < 8 {
                    examples.push(path.clone());
                }
            }
        }
        println!("{} read, {with} with effects, {without_skeleton} of those with no skeleton, {skipped} unread", all.len().div_ceil(step));
        for e in examples {
            println!("  {e}");
        }
    }
}
