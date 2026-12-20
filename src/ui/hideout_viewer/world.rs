//! Levels in 3D: a `.dgr` graph laid out as rooms on its grid of cells, each room's tiles drawn as copies of their `.tgm` cells.
//!
//! The graph's nodes sit on a grid of cells, `RoomUnitSize` tiles each, that overlap their neighbours by `RoomOverlap`
//! tiles. Its edges are lines (cliffs, ledges, roads) drawn from cell to cell. A room says which line crosses each of its
//! sides and how high each corner stands, so a named node takes a room of its tag and every other cell the room whose
//! sides and corners match the lines through it. Lines that raise the ground (a ledge) raise the corners on their right.

use super::{counted, edge_name, edges_meet, file_name, lay, text_of, Bent, Candidate, Decals, Doodads, DoodadSet, Files, FillRoom, Hideout, Kit, Lie, Meshes, Placement, SceneEffects, Terrain, TILE};
use crate::parsers::arm::{ArmFile, Slot};
use crate::parsers::level::DgrGraph;
use crate::parsers::model::pose::Mat4;
use crate::ui::mesh_preview::MeshData;
use std::collections::{HashMap, HashSet, VecDeque};

/// Sides of a cell, in the order a room lists them.
const S: usize = 0;
const E: usize = 1;
const N: usize = 2;
const W: usize = 3;

/// The way each side faces, as a step to the next cell.
const STEP: [[i32; 2]; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];

/// A room the room set offers, as the grid sees it.
struct Room {
    path: String,
    arm: ArmFile,
    tag: String,
    /// Its size in tiles and in cells, unturned.
    tiles: [u32; 2],
    cells: [u32; 2],
    /// The line crossing each side (an `.et` file name, empty for none), and each corner's height: south-west, south-east, north-east, north-west.
    edges: [String; 4],
    corners: [i32; 4],
    weight: u32,
    lies: Vec<Lie>,
}

impl Lie {
    /// A room's or tile's corners (south-west, south-east, north-east, north-west) as they lie once it lies this way.
    pub(super) fn corners<T: Copy>(self, [sw, se, ne, nw]: [T; 4]) -> [T; 4] {
        let sides = if self.mirrored { [se, sw, nw, ne] } else { [sw, se, ne, nw] };
        std::array::from_fn(|i| sides[(i + self.turns as usize) % 4])
    }

    /// The lie a graph or room set names: `I`, `R90`, `R180` or `R270` clockwise, after `F` when then mirrored. A lie
    /// here mirrors first, and a turn then a mirror is the mirror then the turn the other way.
    fn named(name: &str) -> Option<Lie> {
        let (mirrored, rest) = match name.strip_prefix('F') {
            Some(rest) => (true, rest),
            None => (false, name),
        };
        let turns = match rest {
            "I" | "R0" => 0,
            "R90" => 1,
            "R180" => 2,
            "R270" => 3,
            _ => return None,
        };
        Some(Lie { mirrored, turns: if mirrored { (4 - turns) % 4 } else { turns } })
    }
}

/// The lines through the grid's cells and the height of each cell corner.
struct Grid {
    size: [i32; 2],
    /// The line across each side of each cell, by cell and side.
    sides: HashMap<([i32; 2], usize), String>,
    /// Cells a line that clears the ground (`void.et`) runs through.
    void: HashSet<[i32; 2]>,
    /// Corner (i, j) is the south-west corner of cell (i, j).
    heights: HashMap<[i32; 2], i32>,
}

impl Grid {
    fn inside(&self, [x, y]: [i32; 2]) -> bool {
        x >= 0 && y >= 0 && x < self.size[0] && y < self.size[1]
    }

    fn side(&self, cell: [i32; 2], side: usize) -> &str {
        self.sides.get(&(cell, side)).map_or("", String::as_str)
    }

    fn height(&self, corner: [i32; 2]) -> i32 {
        self.heights.get(&corner).copied().unwrap_or(0)
    }

    /// The lines through the cells along one side of a footprint, its south-west cell `at` and `size` cells across.
    fn along(&self, at: [i32; 2], size: [i32; 2], side: usize) -> Vec<&str> {
        let cells: Vec<[i32; 2]> = match side {
            S => (0..size[0]).map(|i| [at[0] + i, at[1]]).collect(),
            N => (0..size[0]).map(|i| [at[0] + i, at[1] + size[1] - 1]).collect(),
            W => (0..size[1]).map(|j| [at[0], at[1] + j]).collect(),
            _ => (0..size[1]).map(|j| [at[0] + size[0] - 1, at[1] + j]).collect(),
        };
        cells.into_iter().map(|c| self.side(c, side)).filter(|l| !l.is_empty()).collect()
    }

    /// The heights of a footprint's corners, south-west first and around.
    fn corners(&self, at: [i32; 2], size: [i32; 2]) -> [i32; 4] {
        [at, [at[0] + size[0], at[1]], [at[0] + size[0], at[1] + size[1]], [at[0], at[1] + size[1]]].map(|c| self.height(c))
    }
}

/// The two corners at the ends of a cell's side.
fn ends(cell: [i32; 2], side: usize) -> [[i32; 2]; 2] {
    let [x, y] = cell;
    match side {
        S => [[x, y], [x + 1, y]],
        E => [[x + 1, y], [x + 1, y + 1]],
        N => [[x, y + 1], [x + 1, y + 1]],
        _ => [[x, y], [x, y + 1]],
    }
}

/// The cells a line passes from `a` to `b`, one side at a time, keeping as near the straight line as it can.
fn walk(a: [i32; 2], b: [i32; 2]) -> Vec<([i32; 2], usize)> {
    let mut steps = Vec::new();
    let mut at = a;
    let off = |p: [i32; 2]| ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])).abs();
    while at != b {
        let across = (at[0] != b[0]).then(|| if b[0] > at[0] { E } else { W });
        let up = (at[1] != b[1]).then(|| if b[1] > at[1] { N } else { S });
        let side = match (across, up) {
            (Some(x), Some(y)) => {
                let next = |s: usize| [at[0] + STEP[s][0], at[1] + STEP[s][1]];
                if off(next(x)) <= off(next(y)) { x } else { y }
            }
            (Some(x), None) => x,
            (None, Some(y)) => y,
            (None, None) => break,
        };
        steps.push((at, side));
        at = [at[0] + STEP[side][0], at[1] + STEP[side][1]];
    }
    steps
}

/// The cell a node's editor coordinate stands in.
fn cell_of(x: f32, y: f32) -> [i32; 2] {
    let pitch = crate::parsers::level::CELL_PITCH;
    [((x - 12.0) / pitch).round() as i32, ((y - 12.0) / pitch).round() as i32]
}

/// The bend points an edge's line passes between its nodes: a count and then that many x, y pairs, after the two nodes.
fn bends(raw: &str) -> Vec<[i32; 2]> {
    let words: Vec<&str> = raw.split_whitespace().collect();
    let count = words.get(2).and_then(|w| w.parse::<usize>().ok()).unwrap_or(0).min(64);
    (0..count).filter_map(|i| Some(cell_of(words.get(3 + i * 2)?.parse().ok()?, words.get(4 + i * 2)?.parse().ok()?))).collect()
}

impl Grid {
    /// Draws every line of the graph across the cells, and raises the corners right of each line that raises the ground.
    fn draw(graph: &DgrGraph, raising: &HashSet<String>) -> Grid {
        let mut grid = Grid { size: [graph.width as i32, graph.height as i32], sides: HashMap::new(), void: HashSet::new(), heights: HashMap::new() };
        // Each side a raising line crosses, as the corner it raises over the other.
        let mut rises: HashMap<([i32; 2], [i32; 2]), i32> = HashMap::new();
        for edge in &graph.edges {
            let (Some(from), Some(to)) = (graph.nodes.get(edge.from), graph.nodes.get(edge.to)) else { continue };
            let line = edge_name(&edge.path);
            let mut points = vec![cell_of(from.x, from.y)];
            points.extend(bends(&edge.raw));
            points.push(cell_of(to.x, to.y));
            let mut steps: Vec<([i32; 2], usize)> = points.windows(2).flat_map(|pair| walk(pair[0], pair[1])).collect();
            // A line that ends on the grid's edge runs on out of it, so the ground either side of it stays apart.
            if let (Some(&(first, side)), Some(&(last, end))) = (steps.first(), steps.last()) {
                let before = [first[0] - STEP[side][0], first[1] - STEP[side][1]];
                if !grid.inside(before) {
                    steps.insert(0, (before, side));
                }
                let after = [last[0] + STEP[end][0], last[1] + STEP[end][1]];
                if !grid.inside([after[0] + STEP[end][0], after[1] + STEP[end][1]]) {
                    steps.push((after, end));
                }
            }
            {
                for (cell, side) in steps {
                    if line == "void.et" {
                        grid.void.insert(cell);
                        grid.void.insert([cell[0] + STEP[side][0], cell[1] + STEP[side][1]]);
                        continue;
                    }
                    let next = [cell[0] + STEP[side][0], cell[1] + STEP[side][1]];
                    grid.sides.insert((cell, side), line.clone());
                    grid.sides.insert((next, (side + 2) % 4), line.clone());
                    if raising.contains(&line) {
                        // Heading along `STEP[side]`, the right hand points this way; the corner on that side stands one storey up.
                        let right = [STEP[side][1], -STEP[side][0]];
                        let [p, q] = ends(cell, side);
                        let (high, low) = if (p[0] - q[0]) * right[0] + (p[1] - q[1]) * right[1] > 0 { (p, q) } else { (q, p) };
                        rises.insert((high, low), 1);
                        rises.insert((low, high), -1);
                    }
                }
            }
        }
        // Corners joined by a side no raising line crosses stand level; spread the heights out from the south-west corner.
        let (w, h) = (grid.size[0], grid.size[1]);
        for start in (0..=h).flat_map(|j| (0..=w).map(move |i| [i, j])) {
            if grid.heights.contains_key(&start) {
                continue;
            }
            grid.heights.insert(start, 0);
            let mut queue = VecDeque::from([start]);
            while let Some(p) = queue.pop_front() {
                let here = grid.heights[&p];
                for d in STEP {
                    let q = [p[0] + d[0], p[1] + d[1]];
                    if q[0] < 0 || q[1] < 0 || q[0] > w || q[1] > h || grid.heights.contains_key(&q) {
                        continue;
                    }
                    grid.heights.insert(q, here - rises.get(&(p, q)).copied().unwrap_or(0));
                    queue.push_back(q);
                }
            }
        }
        let lowest = grid.heights.values().copied().min().unwrap_or(0);
        grid.heights.values_mut().for_each(|v| *v -= lowest);
        grid
    }
}

/// How well a room lying one way fits a footprint: each side's line, then the corners' heights against each other.
fn fit(room: &Room, lie: Lie, grid: &Grid, at: [i32; 2], size: [i32; 2]) -> i32 {
    let edges = lie.edges(room.edges.each_ref());
    let mut score = 0;
    for (side, edge) in edges.iter().enumerate() {
        let lines = grid.along(at, size, side);
        score += match (edge.as_str(), lines.is_empty()) {
            ("", true) => 2,
            ("", false) => -3,
            (want, _) if lines.iter().any(|l| edges_meet(l, want)) => 2,
            _ => -3,
        };
    }
    let have = lie.corners(room.corners);
    let want = grid.corners(at, size);
    let (h0, w0) = (*have.iter().min().unwrap_or(&0), *want.iter().min().unwrap_or(&0));
    if have.iter().zip(&want).all(|(h, w)| h - h0 == w - w0) {
        score += 3;
    }
    score
}

/// A room as the level places it: which room, how it lies, the cell its south-west corner takes and the storey it stands on.
struct Laid {
    room: usize,
    lie: Lie,
    at: [i32; 2],
    storey: i32,
}

/// A room lying one way with its south-west cell at a place, and the cells it spans: one way to lay a named node.
type Spot = (usize, Lie, [i32; 2], [i32; 2]);

/// Picks one of several equally good fits by weight, the same every time for a cell.
fn choose<T: Copy>(options: &[(T, u32)], cell: [i32; 2]) -> Option<T> {
    let total: u64 = options.iter().map(|o| o.1.max(1) as u64).sum();
    let mut roll = ((cell[0] as u64).wrapping_mul(73_856_093) ^ (cell[1] as u64).wrapping_mul(19_349_663) ^ 0x5bd1_e995) % total.max(1);
    for &(option, weight) in options {
        let weight = weight.max(1) as u64;
        if roll < weight {
            return Some(option);
        }
        roll -= weight;
    }
    options.first().map(|o| o.0)
}

/// Lays the graph's rooms on its grid: each named node a room of its tag, then every free cell the plain room that fits it best.
fn lay_rooms(graph: &DgrGraph, rooms: &[Room], grid: &Grid, notes: &mut Vec<String>) -> Vec<Laid> {
    let mut laid: Vec<Laid> = Vec::new();
    let mut taken: HashSet<[i32; 2]> = HashSet::new();
    let mut unnamed = Vec::new();
    for node in graph.nodes.iter().filter(|n| !n.name.is_empty()) {
        let cell = cell_of(node.x, node.y);
        let named = Lie::named(&node.rotation);
        let mut best: Vec<(Spot, i32, u32)> = Vec::new();
        for (r, room) in rooms.iter().enumerate().filter(|(_, r)| r.tag.eq_ignore_ascii_case(&node.name)) {
            for &lie in &room.lies {
                let [u, v] = lie.size(room.cells).map(|c| c as i32);
                for (ox, oy) in (0..v).flat_map(|oy| (0..u).map(move |ox| (ox, oy))) {
                    let at = [cell[0] - ox, cell[1] - oy];
                    let cells: Vec<[i32; 2]> = (0..v).flat_map(|j| (0..u).map(move |i| [at[0] + i, at[1] + j])).collect();
                    if cells.iter().any(|c| !grid.inside(*c) || taken.contains(c)) {
                        continue;
                    }
                    // The graph's own lie for the node is kept where the room may take it; where the room
                    // fits more than one way round it, the node's cell at the room's south-west corner wins.
                    let score = fit(room, lie, grid, at, [u, v]) * 4 + if Some(lie) == named { 1000 } else { 0 } + if (ox, oy) == (0, 0) { 1 } else { 0 };
                    best.push(((r, lie, at, [u, v]), score, room.weight));
                }
            }
        }
        let top = best.iter().map(|b| b.1).max();
        let options: Vec<_> = best.iter().filter(|b| Some(b.1) == top).map(|b| (b.0, b.2)).collect();
        match choose(&options, cell) {
            Some((room, lie, at, size)) => {
                (0..size[1]).flat_map(|j| (0..size[0]).map(move |i| [at[0] + i, at[1] + j])).for_each(|c| {
                    taken.insert(c);
                });
                laid.push(Laid { room, lie, at, storey: storey(&rooms[room], lie, grid, at, size) });
            }
            None => unnamed.push(node.name.clone()),
        }
    }
    unnamed.sort();
    unnamed.dedup();
    if !unnamed.is_empty() {
        notes.push(format!("No room of the room set fits the nodes named {}.", unnamed.join(", ")));
    }
    let plain: Vec<usize> = (0..rooms.len()).filter(|&r| rooms[r].tag.is_empty() && rooms[r].cells == [1, 1]).collect();
    let mut misfits = 0;
    for cell in (0..grid.size[1]).flat_map(|y| (0..grid.size[0]).map(move |x| [x, y])) {
        if taken.contains(&cell) || grid.void.contains(&cell) {
            continue;
        }
        let mut best: Vec<((usize, Lie), i32, u32)> = Vec::new();
        for &r in &plain {
            for &lie in &rooms[r].lies {
                best.push(((r, lie), fit(&rooms[r], lie, grid, cell, [1, 1]), rooms[r].weight));
            }
        }
        let top = best.iter().map(|b| b.1).max();
        let options: Vec<_> = best.iter().filter(|b| Some(b.1) == top).map(|b| (b.0, b.2)).collect();
        if top.is_some_and(|t| t < 11) {
            misfits += 1;
        }
        if let Some((room, lie)) = choose(&options, cell) {
            laid.push(Laid { room, lie, at: cell, storey: storey(&rooms[room], lie, grid, cell, [1, 1]) });
        }
    }
    if misfits > 0 {
        notes.push(format!("{} have no room whose sides and corners match the lines through them, so the nearest is laid.", counted(misfits, "cell")));
    }
    laid
}

/// The storey a room stands on, so its corners meet the grid's.
fn storey(room: &Room, lie: Lie, grid: &Grid, at: [i32; 2], size: [i32; 2]) -> i32 {
    let have = lie.corners(room.corners);
    let want = grid.corners(at, size);
    want.iter().min().unwrap_or(&0) - have.iter().min().unwrap_or(&0)
}

/// The rooms of a room set, read, with the lines and heights of their sides and corners and the lies they may take.
fn read_rooms(kit: &Kit, files: &Files, pitch: u32, overlap: u32, notes: &mut Vec<String>) -> Vec<Room> {
    let paths: Vec<String> = kit.rooms.rooms.iter().map(|r| r.arm_file.clone()).collect();
    let texts = (files.many)(&paths);
    let mut unread = 0;
    let rooms: Vec<Room> = kit
        .rooms
        .rooms
        .iter()
        .zip(texts)
        .filter_map(|(entry, bytes)| {
            let arm = bytes.map(|b| crate::parsers::utils::decode_text_lossy(&b)).and_then(|t| crate::parsers::arm::parse(&t).ok());
            let Some(arm) = arm else {
                unread += 1;
                return None;
            };
            let Slot::K(k) = &arm.root_slot else {
                unread += 1;
                return None;
            };
            let tiles = [k.width, k.height];
            let cells = tiles.map(|t| (t.saturating_sub(overlap) / pitch.max(1)).max(1));
            let edges = k.edges.each_ref().map(|e| e.edge.as_deref().map(edge_name).unwrap_or_default());
            let corners = k.corners.each_ref().map(|c| c.height);
            let mut lies: Vec<Lie> = entry.rotations.iter().filter_map(|r| Lie::named(r)).collect();
            if lies.is_empty() {
                lies = Lie::ALL.to_vec();
            }
            Some(Room { path: entry.arm_file.clone(), tag: arm.tag.clone(), arm, tiles, cells, edges, corners, weight: entry.weight.unwrap_or(1), lies })
        })
        .collect();
    if unread > 0 {
        notes.push(format!("{} of the room set cannot be read.", counted(unread, "room")));
    }
    rooms
}

/// The lines whose crossing raises the ground: those a room shows with its corners at two heights on either end.
fn raising(rooms: &[Room]) -> HashSet<String> {
    let mut lines = HashSet::new();
    for room in rooms {
        let c = room.corners;
        // A side's ends: south is south-west and south-east, and so on around.
        for (side, (a, b)) in [(0, 1), (1, 2), (2, 3), (3, 0)].into_iter().enumerate() {
            if !room.edges[side].is_empty() && c[a] != c[b] {
                lines.insert(room.edges[side].clone());
            }
        }
    }
    lines
}

/// Covers each of `spots` with fill tiles of `tiles`, picked by weight and the spot and turned by it, south-west first.
/// A tile goes where its whole footprint is `free`, shifted back over the spot if it must be, and over another fill tile
/// only where nothing else fits. Each tile laid, with the spot it was laid for: `(tile, its south-west spot, lie, spot)`.
fn fill(spots: &[[i64; 2]], tiles: &[usize], candidates: &[Candidate], free: &dyn Fn([i64; 2]) -> bool) -> Vec<(usize, [i64; 2], Lie, [i64; 2])> {
    let mut laid = Vec::new();
    if tiles.is_empty() {
        return laid;
    }
    let mut spots = spots.to_vec();
    spots.sort_by_key(|s| (s[1], s[0]));
    let mut covered: HashSet<[i64; 2]> = HashSet::new();
    for spot in spots {
        if covered.contains(&spot) {
            continue;
        }
        let hash = (spot[0].rem_euclid(1 << 20) as usize, spot[1].rem_euclid(1 << 20) as usize);
        let first = super::pick(tiles, candidates, hash.0, hash.1);
        let start = tiles.iter().position(|&t| t == first).unwrap_or(0);
        let order: Vec<usize> = tiles[start..].iter().chain(&tiles[..start]).copied().collect();
        let turns = ((hash.0 * 7 + hash.1 * 13) % 4) as u8;
        let mut found = None;
        'search: for overlap in [false, true] {
            for &tile in &order {
                for turn in [turns, (turns + 1) % 4] {
                    let lie = Lie { mirrored: false, turns: turn };
                    let [w, h] = lie.size(candidates[tile].header.size).map(|v| v as i64);
                    for (dy, dx) in (0..h).flat_map(|dy| (0..w).map(move |dx| (dy, dx))) {
                        let at = [spot[0] - dx, spot[1] - dy];
                        let footprint = (0..h).flat_map(|j| (0..w).map(move |i| [at[0] + i, at[1] + j]));
                        if footprint.clone().all(|s| free(s) && (overlap || !covered.contains(&s))) {
                            found = Some((tile, at, lie, footprint.collect::<Vec<_>>()));
                            break 'search;
                        }
                    }
                }
            }
        }
        if let Some((tile, at, lie, footprint)) = found {
            covered.extend(footprint);
            laid.push((tile, at, lie, spot));
        }
    }
    laid
}

/// The tiles and rooms a fill takes: its section's, else the default section's; a forced blank only the default
/// section's blank tiles, and no room.
fn fill_section<'k>(kit: &'k Kit, name: &str) -> (Vec<usize>, &'k [FillRoom]) {
    if name.eq_ignore_ascii_case("forcedblank") {
        let default = kit.fill("default");
        let blank: Vec<usize> = default.iter().copied().filter(|&t| file_name(&kit.candidates[t].path).to_ascii_lowercase().starts_with("blank")).collect();
        return (if blank.is_empty() { default.to_vec() } else { blank }, &[]);
    }
    let section = if kit.fill(name).is_empty() && kit.fill_rooms(name).is_empty() { "default" } else { name };
    (kit.fill(section).to_vec(), kit.fill_rooms(section))
}

/// A fill room laid over fill: which of its section's rooms, how it lies, its south-west spot and the storey it stands on.
#[derive(Debug, PartialEq)]
struct FillLaid {
    room: usize,
    lie: Lie,
    at: [i64; 2],
    storey: i32,
}

/// A spot's roll, the same every time for the spot.
fn mix([x, y]: [i64; 2]) -> u64 {
    let mut h = (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (y as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
    h ^= h >> 31;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^ (h >> 33)
}

/// Lays fill rooms over `spots`, south-west first. At each spot a roll over the weights of the section's tiles
/// (`tile_weight`, all told) and rooms picks a room as often as its weight says; it goes there, its south-west corner on
/// the spot, lying one of the ways it names, where its whole footprint is `free` and `level` stands it on one storey.
/// The rooms laid, and the spots they leave to tiles.
fn fill_with_rooms(spots: &[[i64; 2]], tile_weight: u64, rooms: &[FillRoom], free: &dyn Fn([i64; 2]) -> bool, level: &dyn Fn(&[[i64; 2]]) -> Option<i32>) -> (Vec<FillLaid>, Vec<[i64; 2]>) {
    let mut spots = spots.to_vec();
    spots.sort_by_key(|s| (s[1], s[0]));
    let room_weight: u64 = rooms.iter().map(|r| r.weight.max(1) as u64).sum();
    let (mut laid, mut covered) = (Vec::new(), HashSet::new());
    if room_weight > 0 {
        for &spot in &spots {
            if covered.contains(&spot) {
                continue;
            }
            let hash = mix(spot);
            let Some(mut roll) = (hash % (tile_weight + room_weight)).checked_sub(tile_weight) else { continue };
            let room = rooms
                .iter()
                .position(|r| {
                    let weight = r.weight.max(1) as u64;
                    roll.checked_sub(weight).map(|rest| roll = rest).is_none()
                })
                .unwrap_or(0);
            let named: Vec<Lie> = rooms[room].rotations.iter().filter_map(|r| Lie::named(r)).collect();
            let lies = if named.is_empty() { Lie::ALL.to_vec() } else { named };
            let start = (hash >> 40) as usize % lies.len();
            for k in 0..lies.len() {
                let lie = lies[(start + k) % lies.len()];
                let [w, h] = lie.size(rooms[room].size).map(|v| v as i64);
                let footprint: Vec<[i64; 2]> = (0..h).flat_map(|j| (0..w).map(move |i| [spot[0] + i, spot[1] + j])).collect();
                if !footprint.iter().all(|&s| free(s) && !covered.contains(&s)) {
                    continue;
                }
                let Some(storey) = level(&footprint) else { continue };
                covered.extend(footprint);
                laid.push(FillLaid { room, lie, at: spot, storey });
                break;
            }
        }
    }
    let left = spots.into_iter().filter(|s| !covered.contains(s)).collect();
    (laid, left)
}

/// The turn `a` then `b` as one: `b` turns first, as a point sees them.
fn turned(a: super::Turn, b: super::Turn) -> super::Turn {
    std::array::from_fn(|i| std::array::from_fn(|j| a[i][0] * b[0][j] + a[i][1] * b[1][j]))
}

/// The fill section each ground type (`.gt`) names, read once each.
#[derive(Default)]
pub(super) struct Sections(HashMap<String, String>);

impl Sections {
    /// The fill section a ground type names: its own name where the tile set fills it, else `default`.
    fn of(&mut self, kit: &Kit, files: &Files, gt: Option<&str>) -> String {
        let Some(gt) = gt else { return "default".to_string() };
        self.0
            .entry(gt.to_ascii_lowercase())
            .or_insert_with(|| {
                let name = text_of(gt, files).and_then(|t| crate::parsers::text_formats::gt::parse(&t).ok()).map(|g| g.name);
                name.filter(|n| !kit.fill(n).is_empty() || !kit.fill_rooms(n).is_empty()).unwrap_or_else(|| "default".to_string())
            })
            .clone()
    }
}

/// Fills a room's fill slots: fill tiles go on to `placements`, and with `rooms_too` fill rooms are laid over them as
/// well. The fill rooms laid, the ground type each slot corner of the room's tiles names, and how many tiles were laid.
#[allow(clippy::type_complexity)]
fn fill_slots<'k>(kit: &'k Kit, files: &Files, arm: &ArmFile, placements: &mut Vec<Placement>, rooms_too: bool, sections: &mut Sections) -> (Vec<(&'k FillRoom, FillLaid)>, HashMap<[i64; 2], String>, usize) {
    let candidates = kit.candidates.as_slice();
    // The room's fill slots take fill, standing as high as the slots' corners about them.
    let mut heights: HashMap<[i64; 2], i32> = HashMap::new();
    for p in placements.iter() {
        let [w, h] = p.lie.size(candidates[p.tile].header.size).map(|v| v as i64);
        for (k, d) in [[0, 0], [w, 0], [w, h], [0, h]].into_iter().enumerate() {
            heights.insert([p.at[0] + d[0], p.at[1] + d[1]], p.corners[k]);
        }
    }
    // The ground type each slot corner of the room's tiles names, and the same corners in the world for the fill beyond.
    let mut grounds: HashMap<[i64; 2], String> = HashMap::new();
    for (row, line) in arm.grid.iter().enumerate() {
        for (col, slot) in line.iter().enumerate() {
            let Slot::K(k) = slot else { continue };
            let at = super::corner(col, row, k);
            let (w, h) = (k.width as i64, k.height as i64);
            for (c, d) in k.corners.iter().zip([[0, 0], [w, 0], [w, h], [0, h]]) {
                if let Some(gt) = c.ground.as_deref().filter(|g| !g.is_empty()) {
                    grounds.entry([at[0] + d[0], at[1] + d[1]]).or_insert_with(|| gt.to_string());
                }
            }
        }
    }
    // An `F` slot names its section; an `s` slot, or an `F` naming none, takes the section of the ground about it.
    let mut slots: HashMap<String, Vec<[i64; 2]>> = HashMap::new();
    for (row, line) in arm.grid.iter().enumerate() {
        for (col, slot) in line.iter().enumerate() {
            let spot = [col as i64, row as i64];
            let name = match slot {
                Slot::F { fill: Some(fill) } => fill.clone(),
                Slot::F { fill: None } | Slot::S => {
                    let gt = [[0, 0], [1, 0], [1, 1], [0, 1]].iter().find_map(|d| grounds.get(&[spot[0] + d[0], spot[1] + d[1]])).cloned();
                    sections.of(kit, files, gt.as_deref())
                }
                _ => continue,
            };
            slots.entry(name).or_default().push(spot);
        }
    }
    let mut sections: Vec<(String, Vec<[i64; 2]>)> = slots.into_iter().collect();
    sections.sort();
    let mut fill_rooms: Vec<(&'k FillRoom, FillLaid)> = Vec::new();
let mut filled = 0;
    for (name, spots) in &sections {
        let free: HashSet<[i64; 2]> = spots.iter().copied().collect();
        let (tiles, rooms) = fill_section(kit, name);
        let rooms = if rooms_too { rooms } else { &[] };
        let tile_weight = tiles.iter().map(|&t| candidates[t].weight.max(1) as u64).sum();
        // A fill room stands where every slot corner about it that a tile gives stands at one storey.
        let level = |footprint: &[[i64; 2]]| -> Option<i32> {
            let mut known = footprint.iter().flat_map(|s| [[0, 0], [1, 0], [1, 1], [0, 1]].map(|d| [s[0] + d[0], s[1] + d[1]])).filter_map(|c| heights.get(&c).copied());
            match known.next() {
                None => Some(0),
                Some(first) => known.all(|k| k == first).then_some(first),
            }
        };
        let (laid, left) = fill_with_rooms(spots, tile_weight, rooms, &|s| free.contains(&s), &level);
        fill_rooms.extend(laid.into_iter().map(|f| (&rooms[f.room], f)));
        let left: HashSet<[i64; 2]> = left.into_iter().collect();
        let open: Vec<[i64; 2]> = spots.iter().copied().filter(|s| left.contains(s)).collect();
        for (tile, at, lie, _) in fill(&open, &tiles, candidates, &|s| left.contains(&s)) {
            let [w, h] = lie.size(candidates[tile].header.size).map(|v| v as i64);
            let around: Vec<i32> = [[0, 0], [w, 0], [w, h], [0, h]].iter().map(|d| heights.get(&[at[0] + d[0], at[1] + d[1]]).copied().unwrap_or(i32::MIN)).collect();
            let known = around.iter().copied().filter(|&v| v != i32::MIN).min().unwrap_or(0);
            let corners = std::array::from_fn(|k| if around[k] == i32::MIN { known } else { around[k] });
            placements.push(Placement { tile, at, lie, corners });
            filled += 1;
        }
    }
    (fill_rooms, grounds, filled)
}

/// A turn and shift in the ground plane, then a height, as the rows of a matrix acting on a point.
fn matrix(m: super::Turn, o: [f32; 3]) -> Mat4 {
    [[m[0][0], m[1][0], 0.0, 0.0], [m[0][1], m[1][1], 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [o[0], o[1], o[2], 1.0]]
}

impl Hideout {
    /// A hideout room's fill: the tiles over its fill slots go on to `placements`, and the fill rooms laid over them come
    /// back built, as parts of the room's ground, with each one's room and where it lies, for its doodads and decals.
    #[allow(clippy::type_complexity)]
    pub(super) fn fill_hideout<'k>(&mut self, kit: &'k Kit, files: &Files, arm: &ArmFile, placements: &mut Vec<Placement>, terrain: &Terrain) -> (Vec<super::Part>, Vec<super::FillBuilt<'k>>) {
        let candidates = kit.candidates.as_slice();
        let mut sections = Sections::default();
        let (rooms, _, filled) = fill_slots(kit, files, arm, placements, true, &mut sections);
        let (mut meshes, mut bent) = (Meshes::new(), Bent::new());
        let (mut parts, mut built) = (Vec::new(), Vec::new());
        let mut tiles: HashMap<String, usize> = self.tiles.drain(..).collect();
        for (room, laid) in &rooms {
            let (mf, of) = laid.lie.transform(room.size[0] as f32 * TILE, room.size[1] as f32 * TILE);
            let shift = [of[0] + laid.at[0] as f32 * TILE, of[1] + laid.at[1] as f32 * TILE, -(laid.storey as f32) * terrain.storey];
            let mut scratch = Hideout::empty();
            let mut inner = scratch.place(&room.arm, candidates);
            fill_slots(kit, files, &room.arm, &mut inner, false, &mut sections);
            let cells = scratch.read_cells(candidates, &inner, files, &mut meshes, terrain.ground.as_deref());
            let own = lay(candidates, &inner, &cells, &meshes, &mut bent, terrain.storey);
            let ground: Vec<_> = own.iter().map(|(_, _, mesh, tm, to)| (&**mesh, *tm, *to)).collect();
            let ground = (!ground.is_empty()).then(|| crate::ui::mesh_preview::assemble(&ground));
            for (i, name, mesh, tm, to) in own {
                let at = [mf[0][0] * to[0] + mf[0][1] * to[1] + shift[0], mf[1][0] * to[0] + mf[1][1] * to[1] + shift[1], to[2] + shift[2]];
                parts.push((i, name, mesh, turned(mf, tm), at));
            }
            for (path, uses) in scratch.tiles {
                *tiles.entry(path).or_default() += uses;
            }
            for note in scratch.left_out {
                if !self.left_out.contains(&note) {
                    self.left_out.push(note);
                }
            }
            built.push(super::FillBuilt { arm: &room.arm, placements: inner, to_room: matrix(mf, shift), ground });
        }
        self.tiles = tiles.into_iter().collect();
        self.tiles.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        if filled + rooms.len() > 0 {
            self.left_out.push(format!("{} and {} of the tile set's fills cover its fill slots.", counted(filled, "tile"), counted(rooms.len(), "fill room")));
        }
        (parts, built)
    }
}

impl Hideout {
    /// The level the `.dgr` at `path` lays out, built by the `master.tsi` it names.
    pub fn level(path: &str, files: &Files) -> Self {
        let mut level = Hideout { name: file_name(path), room: Some(path.to_string()), ..Self::empty() };
        let graph = match text_of(path, files).ok_or_else(|| "The graph is not in the index.".to_string()).and_then(|t| crate::parsers::level::parse_dgr(&t)) {
            Ok(graph) => graph,
            Err(why) => {
                level.left_out.push(format!("The graph cannot be read: {why}"));
                return level;
            }
        };
        let master = crate::ui::links::normalize(&graph.master);
        let kit = match Kit::read(&master, files) {
            Ok(kit) => kit,
            Err(why) => {
                level.left_out.push(why);
                return level;
            }
        };
        level.light_level(path, &kit.folder, files);
        let unit = kit.number("RoomUnitSize").unwrap_or(7.0).max(1.0) as u32;
        let overlap = kit.number("RoomOverlap").unwrap_or(1.0).max(0.0) as u32;
        let pitch = unit.saturating_sub(overlap).max(1);
        let terrain = kit.terrain(files);
        let mut notes = Vec::new();
        let rooms = read_rooms(&kit, files, pitch, overlap, &mut notes);
        let grid = Grid::draw(&graph, &raising(&rooms));
        let laid = lay_rooms(&graph, &rooms, &grid, &mut notes);
        level.left_out.extend(notes);
        let extent = grid.size.map(|c| (c as u32 * pitch + overlap) as i64);
        level.build_rooms(&rooms, &laid, &kit, files, pitch, extent, &terrain);
        level.effects = SceneEffects::gather(&level.doodads);
        level
    }

    /// The level's `.env`: through the world area drawn from the graph when the game's tables are at hand, else by the
    /// folder of its tile set.
    fn light_level(&mut self, path: &str, folder: &str, files: &Files) {
        let one = |p: &str| (files.one)(p);
        let found = files.schema.and_then(|schema| crate::parsers::env::level_environment_path(path, schema, &one));
        match found {
            Some(env) => match crate::ui::mesh_preview::lighting::Lighting::load(&crate::ui::links::normalize(&env), &one) {
                Some(lighting) => self.lighting = Some(std::sync::Arc::new(lighting)),
                None => self.left_out.push(format!("{} cannot be read.", file_name(&env))),
            },
            None => self.light(None, folder, files),
        }
    }

    /// Builds every room laid: its tiles, its fill, the doodads and decals it places, each carried into the world where the
    /// room lies; then the fill outside them. Rooms overlap their neighbours by a tile; a tile's place goes to the room laid there first.
    #[allow(clippy::too_many_arguments)]
    fn build_rooms(&mut self, rooms: &[Room], laid: &[Laid], kit: &Kit, files: &Files, pitch: u32, extent: [i64; 2], terrain: &Terrain) {
        let mut build = Builder { kit, files, terrain, meshes: Meshes::new(), bent: Bent::new(), copies: HashMap::new(), owner: HashMap::new(), doodads: Doodads::default(), decals: Decals::default(), tiles: HashMap::new(), used: HashMap::new(), notes: Vec::new(), filled: 0, fill_rooms: 0, grounds: HashMap::new(), sections: Sections::default(), objects: Default::default() };
        for (n, place) in laid.iter().enumerate() {
            let room = &rooms[place.room];
            *build.used.entry(room.path.clone()).or_default() += 1;
            let (m, o) = place.lie.transform(room.tiles[0] as f32 * TILE, room.tiles[1] as f32 * TILE);
            let shift = [place.at[0] as f32 * pitch as f32 * TILE + o[0], place.at[1] as f32 * pitch as f32 * TILE + o[1], -(place.storey as f32) * terrain.storey];
            build.arm(&room.arm, n, m, shift, true);
        }
        build.outside(laid, extent);
        let Builder { copies, mut doodads, decals, tiles, used, mut notes, filled, fill_rooms, objects, .. } = build;
        let (sets, objects_notes) = objects.into_parts();
        doodads.sets.extend(sets);
        notes.extend(objects_notes);
        if filled + fill_rooms > 0 {
            notes.push(format!("{} and {} of the tile set's fills cover its fill slots, void and outside.", counted(filled, "tile"), counted(fill_rooms, "fill room")));
        }
        let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        let mut sets: Vec<DoodadSet> = Vec::new();
        for (name, (mesh, placed)) in copies {
            for at in &placed {
                for corner in [mesh.min, mesh.max] {
                    let p = [0, 1, 2].map(|k| corner[0] * at[0][k] + corner[1] * at[1][k] + corner[2] * at[2][k] + at[3][k]);
                    for k in 0..3 {
                        low[k] = low[k].min(p[k]);
                        high[k] = high[k].max(p[k]);
                    }
                }
            }
            // A bent cell keeps its own name after the path, to tell it from the cell lying level.
            let path = name.split('|').next().unwrap_or(&name).to_string();
            sets.push(DoodadSet { path, mesh, placed, effects: None });
        }
        sets.sort_by(|a, b| a.path.cmp(&b.path));
        if !sets.is_empty() {
            self.ground = Some(crate::ui::mesh_preview::span(low, high));
        } else {
            notes.push("The rooms laid hold no ground of their own.".to_string());
        }
        self.ground_sets = sets;
        let mut tiles: Vec<(String, usize)> = tiles.into_iter().collect();
        tiles.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        self.tiles = tiles;
        let mut used: Vec<(String, usize)> = used.into_iter().collect();
        used.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        self.rooms = used;
        self.left_out.extend(notes);
        self.left_out.extend(doodads.notes("the rooms'"));
        self.left_out.extend(decals.notes());
        self.doodads = doodads.sets;
        self.decals = decals.laid;
    }
}

/// What building a level gathers as it goes: the ground's cells as copies, which room holds each tile spot, the doodads
/// and decals stood, and how often each tile and room is used.
struct Builder<'a> {
    kit: &'a Kit,
    files: &'a Files<'a>,
    terrain: &'a Terrain,
    meshes: Meshes,
    bent: Bent,
    copies: HashMap<String, (std::sync::Arc<MeshData>, Vec<Mat4>)>,
    owner: HashMap<[i64; 2], usize>,
    doodads: Doodads,
    decals: Decals,
    tiles: HashMap<String, usize>,
    used: HashMap<String, usize>,
    notes: Vec<String>,
    /// Fill tiles and fill rooms laid.
    filled: usize,
    fill_rooms: usize,
    /// The ground type (`.gt`) the rooms' slot corners name, by corner in world tiles, and each ground's fill section.
    grounds: HashMap<[i64; 2], String>,
    sections: Sections,
    /// Each tile's own objects, stood as the rooms' tiles are laid.
    objects: super::TileObjects,
}

impl<'a> Builder<'a> {
    /// Builds a room's tiles, the fill over its fill slots and the doodads and decals it places, as room `n`, carried into
    /// the world by the turn `m` and then `shift`. Over a room's fill go fill rooms as well as tiles; over a fill room's, tiles.
    fn arm(&mut self, arm: &ArmFile, n: usize, m: super::Turn, shift: [f32; 3], rooms_too: bool) {
        let kit: &'a Kit = self.kit;
        let candidates = kit.candidates.as_slice();
        let to_world = matrix(m, shift);
        let tile_of = |[x, y]: [f32; 2]| -> [i64; 2] {
            let at = [m[0][0] * x + m[0][1] * y + shift[0], m[1][0] * x + m[1][1] * y + shift[1]];
            [(at[0] / TILE).floor() as i64, (at[1] / TILE).floor() as i64]
        };
        let mut scratch = Hideout::empty();
        let mut placements: Vec<Placement> = scratch.place(arm, candidates);
        let (fill_rooms, grounds, filled) = fill_slots(kit, self.files, arm, &mut placements, rooms_too, &mut self.sections);
        self.filled += filled;
        if rooms_too {
            for (&[x, y], gt) in &grounds {
                let (x, y) = (x as f32 * TILE, y as f32 * TILE);
                let at = [m[0][0] * x + m[0][1] * y + shift[0], m[1][0] * x + m[1][1] * y + shift[1]];
                self.grounds.entry([(at[0] / TILE).round() as i64, (at[1] / TILE).round() as i64]).or_insert_with(|| gt.clone());
            }
        }
        // A tile whose every place another room already holds is that room's to draw.
        let owner = &mut self.owner;
        placements.retain(|p| {
            let [w, h] = p.lie.size(candidates[p.tile].header.size);
            let spots: Vec<[i64; 2]> = (0..h).flat_map(|j| (0..w).map(move |i| (i, j))).map(|(i, j)| tile_of([(p.at[0] as f32 + i as f32 + 0.5) * TILE, (p.at[1] as f32 + j as f32 + 0.5) * TILE])).collect();
            if spots.iter().all(|s| owner.get(s).is_some_and(|&o| o != n)) {
                return false;
            }
            spots.into_iter().for_each(|s| {
                owner.entry(s).or_insert(n);
            });
            true
        });
        self.objects.stand(candidates, &placements, self.files, &to_world, self.terrain.storey);
        let cells = scratch.read_cells(candidates, &placements, self.files, &mut self.meshes, self.terrain.ground.as_deref());
        let parts = lay(candidates, &placements, &cells, &self.meshes, &mut self.bent, self.terrain.storey);
        for (_, name, mesh, tm, to) in &parts {
            let at = [m[0][0] * to[0] + m[0][1] * to[1] + shift[0], m[1][0] * to[0] + m[1][1] * to[1] + shift[1], to[2] + shift[2]];
            self.copies.entry(name.clone()).or_insert_with(|| (mesh.clone(), Vec::new())).1.push(matrix(turned(m, *tm), at));
        }
        // The room's own ground, joined, only to stand its doodads and decals on.
        let ground: Vec<_> = parts.iter().map(|(_, _, mesh, tm, to)| (&**mesh, *tm, *to)).collect();
        if !ground.is_empty() {
            scratch.ground = Some(crate::ui::mesh_preview::assemble(&ground));
        }
        let owner = &self.owner;
        let keep = |spot: [f32; 2]| owner.get(&tile_of(spot)).is_none_or(|&o| o == n);
        scratch.stand_doodads(arm, self.files, &mut self.doodads, &to_world, &keep);
        scratch.lay_decals(arm, self.files, &mut self.decals, &to_world, &keep);
        for (path, uses) in scratch.tiles {
            *self.tiles.entry(path).or_default() += uses;
        }
        for note in scratch.left_out {
            if !self.notes.contains(&note) {
                self.notes.push(note);
            }
        }
        for (room, laid) in fill_rooms {
            self.fill_room(room, &laid, n, m, shift);
        }
    }

    /// Builds a fill room laid over fill, as room `n`, where the room or ground it fills is carried by `m` and `shift`.
    fn fill_room(&mut self, room: &FillRoom, laid: &FillLaid, n: usize, m: super::Turn, shift: [f32; 3]) {
        let (mf, of) = laid.lie.transform(room.size[0] as f32 * TILE, room.size[1] as f32 * TILE);
        let o = [of[0] + laid.at[0] as f32 * TILE, of[1] + laid.at[1] as f32 * TILE];
        let at = [m[0][0] * o[0] + m[0][1] * o[1] + shift[0], m[1][0] * o[0] + m[1][1] * o[1] + shift[1], shift[2] - laid.storey as f32 * self.terrain.storey];
        *self.used.entry(room.path.clone()).or_default() += 1;
        self.fill_rooms += 1;
        self.arm(&room.arm, n, turned(m, mf), at, false);
    }

    /// Lays fill over every spot no room holds, out to `OuterBufferSize` tiles past the rooms, each as high as the room
    /// nearest it stands: the default section's tiles and rooms within the graph's `extent` in tiles (its void cells), the
    /// outer ground type's past it.
    fn outside(&mut self, laid: &[Laid], extent: [i64; 2]) {
        let kit: &'a Kit = self.kit;
        let candidates = kit.candidates.as_slice();
        if self.owner.is_empty() {
            return;
        }
        let owner = std::mem::take(&mut self.owner);
        let buffer = kit.number("OuterBufferSize").unwrap_or(0.0).max(0.0) as i64;
        let (x0, x1) = (owner.keys().map(|k| k[0]).min().unwrap_or(0) - buffer, owner.keys().map(|k| k[0]).max().unwrap_or(0) + buffer);
        let (y0, y1) = (owner.keys().map(|k| k[1]).min().unwrap_or(0) - buffer, owner.keys().map(|k| k[1]).max().unwrap_or(0) + buffer);
        // Each open spot is as high as the room nearest it, spread out from the rooms' edges.
        let mut nearest: HashMap<[i64; 2], usize> = HashMap::new();
        let mut queue: VecDeque<[i64; 2]> = VecDeque::new();
        for (&spot, &n) in &owner {
            nearest.insert(spot, n);
            queue.push_back(spot);
        }
        while let Some(p) = queue.pop_front() {
            let n = nearest[&p];
            for d in STEP {
                let q = [p[0] + d[0] as i64, p[1] + d[1] as i64];
                if q[0] < x0 || q[0] > x1 || q[1] < y0 || q[1] > y1 || nearest.contains_key(&q) {
                    continue;
                }
                nearest.insert(q, n);
                queue.push_back(q);
            }
        }
        let storey_at = |s: [i64; 2]| nearest.get(&s).map_or(0, |&n| laid.get(n).map_or(0, |l| l.storey));
        let level = |footprint: &[[i64; 2]]| {
            let first = storey_at(footprint[0]);
            footprint.iter().all(|&s| storey_at(s) == first).then_some(first)
        };
        let within = |s: [i64; 2]| (0..extent[0]).contains(&s[0]) && (0..extent[1]).contains(&s[1]);
        let open: Vec<[i64; 2]> = (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| [x, y])).filter(|s| !owner.contains_key(s)).collect();
        // A void spot takes the section of the ground at the room corner nearest it.
        let mut ground: HashMap<[i64; 2], String> = HashMap::new();
        let mut queue: VecDeque<[i64; 2]> = VecDeque::new();
        for (&point, gt) in &self.grounds {
            ground.insert(point, gt.clone());
            queue.push_back(point);
        }
        while let Some(p) = queue.pop_front() {
            for d in STEP {
                let q = [p[0] + d[0] as i64, p[1] + d[1] as i64];
                if q[0] < x0 || q[0] > x1 + 1 || q[1] < y0 || q[1] > y1 + 1 || ground.contains_key(&q) {
                    continue;
                }
                let gt = ground[&p].clone();
                ground.insert(q, gt);
                queue.push_back(q);
            }
        }
        let mut by_section: HashMap<String, Vec<[i64; 2]>> = HashMap::new();
        for &spot in open.iter().filter(|&&s| within(s)) {
            let section = self.sections.of(kit, self.files, ground.get(&spot).map(String::as_str));
            by_section.entry(section).or_default().push(spot);
        }
        let mut groups: Vec<(String, Vec<[i64; 2]>)> = by_section.into_iter().collect();
        groups.sort();
        match kit.outer.as_deref() {
            Some(outer) => groups.push((outer.to_string(), open.iter().copied().filter(|&s| !within(s)).collect())),
            None => self.notes.push("The tile set names no outer ground, so nothing is laid past its rooms.".to_string()),
        }
        let mut fills: Vec<(&'a FillRoom, FillLaid)> = Vec::new();
        let mut placements: Vec<Placement> = Vec::new();
        for (name, spots) in groups {
            let (tiles, rooms) = fill_section(kit, &name);
            if spots.is_empty() {
                continue;
            }
            if tiles.is_empty() && rooms.is_empty() {
                self.notes.push(format!("The tile set has no fill for its ground {name}."));
                continue;
            }
            let free: HashSet<[i64; 2]> = spots.iter().copied().collect();
            let tile_weight = tiles.iter().map(|&t| candidates[t].weight.max(1) as u64).sum();
            let (laid_rooms, left) = fill_with_rooms(&spots, tile_weight, rooms, &|s| free.contains(&s), &level);
            fills.extend(laid_rooms.into_iter().map(|f| (&rooms[f.room], f)));
            let left: HashSet<[i64; 2]> = left.into_iter().collect();
            let open: Vec<[i64; 2]> = spots.into_iter().filter(|s| left.contains(s)).collect();
            placements.extend(fill(&open, &tiles, candidates, &|s| left.contains(&s)).into_iter().map(|(tile, at, lie, spot)| Placement { tile, at, lie, corners: [storey_at(spot); 4] }));
        }
        self.filled += placements.len();
        self.objects.stand(candidates, &placements, self.files, &crate::parsers::model::pose::IDENTITY, self.terrain.storey);
        let mut scratch = Hideout::empty();
        let cells = scratch.read_cells(candidates, &placements, self.files, &mut self.meshes, self.terrain.ground.as_deref());
        for (_, name, mesh, turn, at) in lay(candidates, &placements, &cells, &self.meshes, &mut self.bent, self.terrain.storey) {
            self.copies.entry(name).or_insert_with(|| (mesh.clone(), Vec::new())).1.push(matrix(turn, at));
        }
        for (path, uses) in scratch.tiles {
            *self.tiles.entry(path).or_default() += uses;
        }
        for note in scratch.left_out {
            if !self.notes.contains(&note) {
                self.notes.push(note);
            }
        }
        self.owner = owner;
        // Each fill room laid outside counts as a room of its own, past the level's, so no room's doodads give way to it.
        for (k, (room, f)) in fills.iter().enumerate() {
            self.fill_room(room, f, laid.len() + k, crate::ui::mesh_preview::UNTURNED, [0.0; 3]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(nodes: &[(f32, f32, &str, &str)], edges: &[(usize, usize, &str)], size: [u32; 2]) -> DgrGraph {
        let at = |c: f32| 12.0 + c * crate::parsers::level::CELL_PITCH;
        DgrGraph {
            width: size[0],
            height: size[1],
            nodes: nodes.iter().map(|&(x, y, name, rotation)| crate::parsers::level::DgrNode { x: at(x), y: at(y), tile_refs: Vec::new(), name: name.into(), rotation: rotation.into(), raw: String::new() }).collect(),
            edges: edges.iter().map(|&(from, to, path)| crate::parsers::level::DgrEdge { from, to, path: path.into(), raw: format!("{from} {to} 0 100") }).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn fill_tiles_cover_open_spots_without_stepping_on_rooms() {
        let tile = |size| Candidate { path: String::new(), header: crate::parsers::tdt::TdtHeader { version: 14, tgts: Vec::new(), tag: String::new(), size, edges: Default::default(), base: None, corners: [0; 4] }, weight: 1 };
        let candidates = [tile([3, 3])];
        // A strip 12 by 3 between rooms takes four tiles side by side.
        let strip: Vec<[i64; 2]> = (0..3).flat_map(|y| (0..12).map(move |x| [x, y])).collect();
        let inside: HashSet<[i64; 2]> = strip.iter().copied().collect();
        let laid = fill(&strip, &[0], &candidates, &|s| inside.contains(&s));
        assert_eq!(laid.iter().map(|l| l.1).collect::<Vec<_>>(), [[0, 0], [3, 0], [6, 0], [9, 0]]);
        // A ring 4 wide round a room 2 by 2: every open spot is covered, and no tile steps on the room.
        let room = |s: [i64; 2]| (0..2).contains(&s[0]) && (0..2).contains(&s[1]);
        let open: Vec<[i64; 2]> = (-4..6).flat_map(|y| (-4..6).map(move |x| [x, y])).filter(|&s| !room(s)).collect();
        let laid = fill(&open, &[0], &candidates, &|s| !room(s));
        let covered: HashSet<[i64; 2]> = laid.iter().flat_map(|l| (0..3).flat_map(move |j| (0..3).map(move |i| [l.1[0] + i, l.1[1] + j]))).collect();
        assert!(open.iter().all(|s| covered.contains(s)));
        assert!(!covered.iter().any(|&s| room(s)));
    }

    #[test]
    fn fill_rooms_take_free_level_ground_and_leave_the_rest_to_tiles() {
        let room = |size, rotations: &[&str]| FillRoom { path: String::new(), arm: ArmFile::default(), size, weight: 1, rotations: rotations.iter().map(|r| r.to_string()).collect() };
        // With no tile weight every free spot rolls a room: a 2 by 3 room, laid only unturned, tiles a 4 by 6 field in four.
        let field: Vec<[i64; 2]> = (0..6).flat_map(|y| (0..4).map(move |x| [x, y])).collect();
        let inside: HashSet<[i64; 2]> = field.iter().copied().collect();
        let (laid, left) = fill_with_rooms(&field, 0, &[room([2, 3], &["I"])], &|s| inside.contains(&s), &|_| Some(2));
        assert_eq!(laid.iter().map(|l| l.at).collect::<Vec<_>>(), [[0, 0], [2, 0], [0, 3], [2, 3]]);
        assert!(laid.iter().all(|l| l.storey == 2 && l.lie == Lie::default()));
        assert!(left.is_empty());
        // Where the ground under it is not level, or the room does not fit, the spots go to tiles.
        let (laid, left) = fill_with_rooms(&field, 0, &[room([2, 3], &["I"])], &|s| inside.contains(&s), &|_| None);
        assert!(laid.is_empty());
        assert_eq!(left.len(), field.len());
        let strip: Vec<[i64; 2]> = (0..4).map(|x| [x, 0]).collect();
        let (laid, left) = fill_with_rooms(&strip, 0, &[room([2, 3], &["I"])], &|s| s[1] == 0, &|_| Some(0));
        assert!(laid.is_empty() && left.len() == 4);
        // Turned a quarter it lies 3 by 2, and fits a strip 3 high.
        let (laid, _) = fill_with_rooms(&field, 0, &[room([3, 2], &["R90"])], &|s| inside.contains(&s), &|_| Some(0));
        assert!(laid.iter().all(|l| l.lie.turns == 1));
        assert_eq!(laid.len(), 4);
        // With the tiles' weight far above the rooms', almost every spot is left to tiles.
        let (laid, left) = fill_with_rooms(&field, 1_000_000, &[room([1, 1], &[])], &|s| inside.contains(&s), &|_| Some(0));
        assert!(laid.len() < 2 && left.len() + laid.len() == field.len());
    }

    #[test]
    fn a_fill_room_turned_inside_a_turned_room_lands_where_both_turns_take_it() {
        let quarter = Lie { mirrored: false, turns: 1 }.transform(1.0, 1.0).0;
        let half = turned(quarter, quarter);
        assert_eq!(half, Lie { mirrored: false, turns: 2 }.transform(1.0, 1.0).0);
        // `b` turns first: a mirror then a quarter turn is the room's quarter turn of a mirrored fill room.
        let mirror = Lie { mirrored: true, turns: 0 }.transform(1.0, 1.0).0;
        let p = [1.0, 2.0];
        let both = turned(quarter, mirror);
        let step = |m: super::super::Turn, p: [f32; 2]| [m[0][0] * p[0] + m[0][1] * p[1], m[1][0] * p[0] + m[1][1] * p[1]];
        assert_eq!(step(both, p), step(quarter, step(mirror, p)));
    }

    #[test]
    fn a_line_walks_from_cell_to_cell_near_the_straight_way() {
        assert_eq!(walk([0, 0], [3, 0]), vec![([0, 0], E), ([1, 0], E), ([2, 0], E)]);
        assert_eq!(walk([2, 2], [2, 0]), vec![([2, 2], S), ([2, 1], S)]);
        let slant = walk([0, 0], [2, 2]);
        assert_eq!(slant.len(), 4);
        // It turns at every step rather than running along one axis first.
        assert_eq!(slant.iter().map(|s| s.1).collect::<Vec<_>>(), vec![E, N, E, N]);
        assert!(walk([1, 1], [1, 1]).is_empty());
    }

    #[test]
    fn a_lie_is_named_as_the_graph_names_it_and_turns_corners_with_sides() {
        assert_eq!(Lie::named("I"), Some(Lie { mirrored: false, turns: 0 }));
        assert_eq!(Lie::named("R270"), Some(Lie { mirrored: false, turns: 3 }));
        assert_eq!(Lie::named("FR90"), Some(Lie { mirrored: true, turns: 3 }));
        assert_eq!(Lie::named("FR180"), Some(Lie { mirrored: true, turns: 2 }));
        assert_eq!(Lie::named("(any)"), None);
        // A quarter turn takes the south side to the west, and the south-east corner to the south-west.
        let turn = Lie { mirrored: false, turns: 1 };
        assert_eq!(turn.edges(["s", "e", "n", "w"]), ["e", "n", "w", "s"]);
        assert_eq!(turn.corners(["sw", "se", "ne", "nw"]), ["se", "ne", "nw", "sw"]);
        let mirror = Lie { mirrored: true, turns: 0 };
        assert_eq!(mirror.edges(["s", "e", "n", "w"]), ["s", "w", "n", "e"]);
        assert_eq!(mirror.corners(["sw", "se", "ne", "nw"]), ["se", "sw", "nw", "ne"]);
    }

    #[test]
    fn a_raising_line_lifts_the_corners_on_its_right() {
        // A ledge running north up the middle of a 2 by 3 grid: the east half stands a storey up.
        let g = graph(&[(0.0, 0.0, "", "(any)"), (0.0, 2.0, "", "(any)")], &[(0, 1, "Metadata/Terrain/Woods/Ledge/woods_ledge.et")], [2, 3]);
        let raising = HashSet::from(["woods_ledge.et".to_string()]);
        let grid = Grid::draw(&g, &raising);
        assert_eq!(grid.side([0, 0], N), "woods_ledge.et");
        assert_eq!(grid.side([0, 1], S), "woods_ledge.et");
        assert_eq!(grid.side([0, 1], E), "");
        for j in 0..=3 {
            assert_eq!((grid.height([0, j]), grid.height([1, j]), grid.height([2, j])), (0, 1, 1), "row {j}");
        }
        // The same line not raising leaves the ground level.
        let flat = Grid::draw(&g, &HashSet::new());
        assert!(flat.heights.values().all(|&h| h == 0));
    }

    fn room(name: &str, tag: &str, edges: [&str; 4], corners: [i32; 4]) -> Room {
        Room { path: name.into(), arm: ArmFile::default(), tag: tag.into(), tiles: [7, 7], cells: [1, 1], edges: edges.map(String::from), corners, weight: 1, lies: Lie::ALL.to_vec() }
    }

    #[test]
    fn each_cell_takes_the_room_its_lines_and_heights_fit() {
        let g = graph(&[(0.0, 0.0, "", "(any)"), (0.0, 2.0, "", "(any)")], &[(0, 1, "Metadata/x/woods_ledge.et")], [2, 3]);
        let rooms = vec![room("fill", "", ["", "", "", ""], [0; 4]), room("ledge", "", ["", "woods_ledge.et", "", "woods_ledge.et"], [0, 0, 1, 1])];
        let grid = Grid::draw(&g, &raising(&rooms));
        let laid = lay_rooms(&g, &rooms, &grid, &mut Vec::new());
        assert_eq!(laid.len(), 6);
        let at = |cell: [i32; 2]| laid.iter().find(|l| l.at == cell).unwrap();
        // The line's cells take the ledge, turned so its high side is east; the fill east of it stands a storey up.
        for y in 0..3 {
            let l = at([0, y]);
            assert_eq!(rooms[l.room].path, "ledge", "cell 0,{y}");
            let corners = l.lie.corners(rooms[l.room].corners);
            assert_eq!((corners[1], corners[0]), (1, 0), "high side east at 0,{y}");
            assert_eq!(rooms[at([1, y]).room].path, "fill");
            assert_eq!(at([1, y]).storey, 1);
        }
    }

    /// Prints how a real level's graph is laid out: the master's settings, each cell's room, lie and storey, and for each
    /// named node whether the lie the fit picks is the one the graph names.
    #[test]
    #[ignore = "needs the game files"]
    fn a_real_level_lays_out() {
        let (reader, steam, index) = crate::parsers::real_install();
        let one = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()));
        let many = |paths: &[String]| crate::bundles::extract::extract_many(paths, &index, reader.as_ref(), steam.as_ref());
        let files = Files { one: &one, many: &many, schema: None };
        let path = std::env::var("LEVEL").unwrap_or_else(|_| "metadata/terrain/gallows/act1/1_11/graphs/huntinggroundse_n.dgr".to_string());
        let graph = crate::parsers::level::parse_dgr(&text_of(&path, &files).unwrap()).unwrap();
        let kit = Kit::read(&crate::ui::links::normalize(&graph.master), &files).unwrap();
        for e in &kit.tsi.entries {
            println!("tsi {} = {}", e.key, e.value);
        }
        let unit = kit.number("RoomUnitSize").unwrap_or(7.0) as u32;
        let overlap = kit.number("RoomOverlap").unwrap_or(1.0) as u32;
        let mut notes = Vec::new();
        let rooms = read_rooms(&kit, &files, unit - overlap, overlap, &mut notes);
        let raising = raising(&rooms);
        println!("raising lines {raising:?}");
        let grid = Grid::draw(&graph, &raising);
        let laid = lay_rooms(&graph, &rooms, &grid, &mut notes);
        println!("notes {notes:?}");
        for node in graph.nodes.iter().filter(|n| !n.name.is_empty()) {
            let cell = cell_of(node.x, node.y);
            let covers = |l: &Laid| {
                let [u, v] = l.lie.size(rooms[l.room].cells).map(|c| c as i32);
                (0..u).any(|i| (0..v).any(|j| [l.at[0] + i, l.at[1] + j] == cell))
            };
            match laid.iter().find(|l| covers(l) && rooms[l.room].tag.eq_ignore_ascii_case(&node.name)) {
                Some(l) => println!("node {:?} {} at {cell:?}: {} {:?} at {:?}, named {:?}{}", node.name, node.rotation, file_name(&rooms[l.room].path), l.lie, l.at, Lie::named(&node.rotation), if Lie::named(&node.rotation) == Some(l.lie) { "" } else { "  <- differs" }),
                None => println!("node {:?} at {cell:?}: none", node.name),
            }
        }
        for y in (0..grid.size[1]).rev() {
            let row: Vec<String> = (0..grid.size[0])
                .map(|x| match laid.iter().find(|l| l.at == [x, y]) {
                    Some(l) => {
                        let name = file_name(&rooms[l.room].path).trim_end_matches(".arm").to_string();
                        format!("{:<18}{}{}{}", name.chars().take(18).collect::<String>(), if l.lie.mirrored { "F" } else { " " }, l.lie.turns, l.storey)
                    }
                    None => format!("{:<21}", if grid.void.contains(&[x, y]) { "(void)" } else { "" }),
                })
                .collect();
            println!("row {y:>2} {}", row.join("|"));
        }
    }
}
