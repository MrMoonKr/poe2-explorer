//! An `.ao` assembled the way the client builds it (skeleton, skins less hidden shapes, fixed meshes, what it holds) with its animations played on it.

use crate::parsers::model::pose::{Skeleton, IDENTITY};
use crate::parsers::object_dsl::{self, Component, ObjectFile};
use crate::ui::effects::sim::{self, Clock, Poses};
use crate::ui::effects::timeline::Timeline;
use crate::ui::effects::{Effects, Held, Shown, Socket, When};
use crate::ui::links;
use std::collections::HashMap;
use crate::ui::mesh_preview::{Materials, MeshData, MeshPreview, MeshPreviewState, Motion, Pose};
use crate::ui::object_viewer::Loader;
use eframe::egui::{self, Color32, RichText};

const MAX_CHAIN: usize = 12;

/// One file the object was built from, and what became of it.
pub struct Source {
    pub role: &'static str,
    pub path: String,
    pub problem: Option<String>,
}

pub struct AnimatedObject {
    pub sources: Vec<Source>,
    pub skeleton: Option<Skeleton>,
    /// The skeleton is no file's but a lone bone at the origin, which a still model is given to hang things from.
    pub stand_in: bool,
    pub mesh: Option<MeshData>,
    /// Shapes a `SkinMesh` hides, and how many of them the skins had.
    pub hidden: (Vec<String>, usize),
    /// Bone segments for the overlay: `(parent, child)`.
    links: Vec<(usize, usize)>,
    pub effects: Option<Effects>,
    /// The monster variety whose items it carries.
    pub variety: Option<String>,
    /// The box the model fills in the bind pose, with what it holds in place.
    rest: Option<([f32; 3], [f32; 3])>,
    /// Each action its action files name (`Melee`, `SpellProjectile`), with the clips it plays.
    pub actions: Vec<(String, Vec<String>)>,
}

/// What the monster varieties drawn with an object say about it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Carried {
    /// The first variety that carries anything, and each item as `(role, socket, file)`; no id when none does.
    pub variety: Option<String>,
    pub items: Vec<(&'static str, String, String)>,
    /// The action files of every variety drawn with it, which name the timelines its clips play.
    pub acts: Vec<String>,
}

/// What an object's components ask for, with each ancestor's laid down before its child's.
#[derive(Default, Debug, PartialEq)]
struct Recipe {
    skeleton: Option<String>,
    skins: Vec<String>,
    fixed: Vec<String>,
    hide: Vec<String>,
    /// What the object carries, as `(bone or socket, file)`.
    attached: Vec<(String, String)>,
    /// Bones that move with the holder's bones of the same name while the object is held.
    follow: Vec<String>,
    /// Where the object hangs when held, whatever the holder says.
    hang_at: Option<String>,
    sockets: Vec<Socket>,
}

impl Recipe {
    fn read(&mut self, components: &[&Component]) {
        for component in components {
            if component.name == "ClientAnimationController" {
                crate::ui::effects::read_sockets(component, &mut self.sockets);
            }
            for prop in &component.props {
                let value = prop.value.trim().trim_matches('"').to_string();
                match (component.name.as_str(), prop.key.as_str()) {
                    ("ClientAnimationController", "skeleton") if !value.is_empty() => self.skeleton = Some(value),
                    ("ClientAnimationController", "attachment_bones") => self.follow.extend(value.split_whitespace().map(str::to_string)),
                    ("SkinMesh", "skin") if !value.is_empty() && !self.skins.iter().any(|s| s.eq_ignore_ascii_case(&value)) => self.skins.push(value),
                    ("SkinMesh", "remove_skin") => self.skins.retain(|s| !s.eq_ignore_ascii_case(&value)),
                    ("SkinMesh", "hide_segments") => self.hide.extend(value.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)),
                    ("FixedMesh", "fixed_mesh") if !value.is_empty() => self.fixed.push(value),
                    _ => {}
                }
            }
        }
    }

    /// What a file's own `AttachedAnimatedObject` hangs on the object; a file can take off what its ancestors hung.
    fn read_held(&mut self, doc: &ObjectFile) {
        let inherited = self.attached.len();
        let mut clear = false;
        for prop in doc.components.iter().filter(|c| c.name == "BaseAnimationEvents").flat_map(|c| &c.props).filter(|p| p.key == "attach_bone_override") {
            self.hang_at = Some(prop.value.trim().trim_matches('"').to_string()).filter(|v| !v.is_empty());
        }
        for prop in doc.components.iter().filter(|c| c.name == "AttachedAnimatedObject").flat_map(|c| &c.props) {
            let value = prop.value.trim().trim_matches('"');
            match prop.key.as_str() {
                "attached_object" => {
                    // `<root> Metadata/…/Body.ao alias Body_Attach`: the words after the file name it.
                    let mut words = value.split_whitespace();
                    if let (Some(at), Some(path)) = (words.next(), words.next()) {
                        self.attached.push((at.to_string(), path.to_string()));
                    }
                }
                "clear_inherited_attached_objects" => clear = value == "true" || value == "1",
                _ => {}
            }
        }
        if clear {
            self.attached.drain(..inherited);
        }
    }

    fn is_empty(&self) -> bool {
        self.skeleton.is_none() && self.skins.is_empty() && self.fixed.is_empty()
    }
}

/// The components the client reads: those in a `client` block, and in an `.aoc` every one.
pub(crate) fn client_components<'a>(path: &str, doc: &'a ObjectFile) -> Vec<&'a Component> {
    let whole_file = path.to_ascii_lowercase().ends_with(".aoc");
    doc.components.iter().flat_map(|c| if c.name == "client" { c.children.iter().collect() } else if whole_file { vec![c] } else { Vec::new() }).collect()
}

/// The file and its ancestors, each ancestor before the files that extend it.
pub(crate) fn chain(path: &str, loader: &mut Loader<'_>) -> Vec<(String, ObjectFile)> {
    fn visit(path: &str, loader: &mut Loader<'_>, out: &mut Vec<(String, ObjectFile)>, seen: &mut Vec<String>) {
        if seen.len() > MAX_CHAIN || seen.iter().any(|s| s.eq_ignore_ascii_case(path)) {
            return;
        }
        seen.push(path.to_string());
        let Some(bytes) = loader(path) else { return };
        let doc = object_dsl::parse(&crate::parsers::utils::decode_text_lossy(&bytes));
        for parent in &doc.parents {
            visit(&object_dsl::resolve_extends(parent, path), loader, out, seen);
        }
        out.push((path.to_string(), doc));
    }
    let mut out = Vec::new();
    visit(path, loader, &mut out, &mut Vec::new());
    out
}

/// What the files say, and the files themselves; ancestors first.
fn recipe(path: &str, loader: &mut Loader<'_>) -> (Recipe, Vec<(String, ObjectFile)>) {
    let mut recipe = Recipe::default();
    let mut docs = chain(path, loader);
    for (file, doc) in &docs {
        recipe.read(&client_components(file, doc));
        recipe.read_held(doc);
    }
    // PoE 1 once kept the client half of an object in an `.aoc` beside its `.ao`.
    if recipe.is_empty() && path.to_ascii_lowercase().ends_with(".ao") {
        docs = chain(&format!("{}c", path), loader);
        for (file, doc) in &docs {
            recipe.read(&client_components(file, doc));
            recipe.read_held(doc);
        }
    }
    (recipe, docs)
}

/// Named runs of points a fixed mesh keeps, in the model's space.
pub(crate) type Points = Vec<(String, Vec<[f32; 3]>)>;

/// The skins and fixed meshes as one mesh, less the shapes the recipe hides, how many shapes went, and the points the fixed meshes name.
fn assemble(recipe: &Recipe, sources: &mut Vec<Source>, loader: &mut Loader<'_>) -> (Option<MeshData>, usize, Points) {
    let mut mesh: Option<MeshData> = None;
    let mut points = Points::new();
    let mut add = |part: Result<MeshData, String>, role: &'static str, path: String, sources: &mut Vec<Source>| {
        sources.push(Source { role, path, problem: part.as_ref().err().cloned() });
        if let Ok(part) = part {
            match &mut mesh {
                Some(whole) => whole.append(part),
                None => mesh = Some(part),
            }
        }
    };
    for skin in &recipe.skins {
        let path = links::normalize(skin);
        add(read_skin(&path, loader), "skin", path, sources);
    }
    for fixed in &recipe.fixed {
        let path = links::normalize(fixed);
        let read = read_fixed(&path, loader).map(|(part, named)| {
            points.extend(named);
            part
        });
        add(read, "fixed mesh", path, sources);
    }
    let hidden = mesh.as_mut().map_or(0, |m| m.hide_shapes(&recipe.hide));
    (mesh, hidden, points)
}

/// Where something is hung: a bone and an offset into its space, or the model's origin for `<root>`.
fn place(skeleton: &Skeleton, sockets: &[Socket], at: &str) -> Option<(Option<usize>, [f32; 3])> {
    if at.starts_with('<') {
        return Some((None, [0.0; 3]));
    }
    let bone = |n: &str| skeleton.names.iter().position(|b| b.eq_ignore_ascii_case(n));
    if let Some(b) = bone(at) {
        return Some((Some(b), [0.0; 3]));
    }
    let (_, parent, offset) = sockets.iter().rev().find(|(s, _, _)| s.eq_ignore_ascii_case(at))?;
    if parent.is_empty() {
        return Some((None, *offset));
    }
    Some((Some(bone(parent)?), *offset))
}

/// An object hung on another: where, a short name, its files, its own skeleton, its first bone in the holder's skeleton, and for a model with no bones a stand-in blade.
struct Hung {
    at: String,
    name: String,
    docs: Vec<(String, ObjectFile)>,
    skeleton: Skeleton,
    first: usize,
    blade: Option<[[f32; 3]; 2]>,
}

/// Along the model's longest side, from 40% of the way between the grip and the far end to the far end, where weapons with blade bones put them.
fn blade_of(points: &[[f32; 3]]) -> Option<[[f32; 3]; 2]> {
    let (low, high) = bounds(points)?;
    let long = (0..3).max_by(|&a, &b| (high[a] - low[a]).total_cmp(&(high[b] - low[b])))?;
    let tip = if high[long].abs() >= low[long].abs() { high[long] } else { low[long] };
    let point = |along: f32| std::array::from_fn(|k| if k == long { along } else { 0.0 });
    (tip != 0.0).then(|| [point(0.4 * tip), point(tip)])
}

/// Hangs the object or model at `path` from `at` on `skeleton`; returns its mesh, riding the new bones, and what effects on it need.
fn hang(skeleton: &mut Skeleton, sockets: &[Socket], at: &str, path: &str, loader: &mut Loader<'_>) -> Result<(Option<MeshData>, Option<Hung>), String> {
    let fixed = |at: &str, skeleton: &Skeleton| {
        let (bone, offset) = place(skeleton, sockets, at).ok_or_else(|| format!("hangs from {}, which is no bone or socket of the holder", at))?;
        let mut matrix = IDENTITY;
        matrix[3] = [offset[0], offset[1], offset[2], 1.0];
        Ok::<_, String>((bone, matrix))
    };
    let name = path.rsplit('/').next().unwrap_or(path).to_string();
    let lower = path.to_ascii_lowercase();
    if !lower.ends_with(".ao") {
        if lower.ends_with(".sm") {
            let part = read_skin(path, loader)?;
            if part.is_skinned() {
                if let Some(bone) = part.highest_bone().filter(|&b| b as usize >= skeleton.len()) {
                    return Err(format!("names bone {}, and the holder has {} bones", bone, skeleton.len()));
                }
                let mut holder = Skeleton::default();
                holder.names = skeleton.names.clone();
                return Ok((Some(part), Some(Hung { at: at.to_string(), name, docs: Vec::new(), skeleton: holder, first: 0, blade: None })));
            }
            let (bone, offset_matrix) = fixed(at, skeleton)?;
            let mut part = part;
            let socket = skeleton.attach(&format!("{} at {}", name, at), &Skeleton::default(), bone, offset_matrix, &[]);
            let blade = blade_of(&part.positions);
            part.ride(socket + 1, socket);
            return Ok((Some(part), Some(Hung { at: at.to_string(), name, docs: Vec::new(), skeleton: Skeleton::default(), first: socket + 1, blade })));
        }
        let (bone, offset_matrix) = fixed(at, skeleton)?;
        let mut part = read_mesh(path, loader)?;
        let socket = skeleton.attach(&format!("{} at {}", name, at), &Skeleton::default(), bone, offset_matrix, &[]);
        let blade = blade_of(&part.positions);
        part.ride(socket + 1, socket);
        return Ok((Some(part), Some(Hung { at: at.to_string(), name, docs: Vec::new(), skeleton: Skeleton::default(), first: socket + 1, blade })));
    }
    let (held, docs) = recipe(path, loader);
    if held.is_empty() {
        return Err("names no model".to_string());
    }
    let at = held.hang_at.as_deref().unwrap_or(at);
    let (bone, offset_matrix) = fixed(at, skeleton)?;
    let own = match &held.skeleton {
        Some(p) => read_skeleton(&links::normalize(p), loader).map_err(|e| format!("has a skeleton that {}", e))?,
        None => Skeleton::default(),
    };
    let (mut part, _, _) = assemble(&held, &mut Vec::new(), loader);
    if held.skeleton.is_none() && part.as_ref().is_some_and(MeshData::is_skinned) {
        // With no skeleton of its own, a skinned part names the holder's bones, wherever it is said to hang.
        if let Some(bone) = part.as_ref().and_then(MeshData::highest_bone).filter(|&b| b as usize >= skeleton.len()) {
            return Err(format!("has no skeleton of its own and names bone {}, and the holder has {} bones", bone, skeleton.len()));
        }
        let mut holder = Skeleton::default();
        holder.names = skeleton.names.clone();
        return Ok((part, Some(Hung { at: at.to_string(), name, docs, skeleton: holder, first: 0, blade: None })));
    }
    let roots: Vec<String> = own.names.iter().zip(&own.parents).filter(|(_, p)| p.is_none()).map(|(n, _)| n.clone()).collect();
    let mut follow = held.follow.clone();
    // Hung at the origin, its root moves with the holder's root of the same name, so the holder's own movement carries it; hung at a bone, it is modelled in that bone's space.
    match bone {
        None => follow.extend(roots),
        Some(_) => follow.retain(|f| !roots.iter().any(|r| r.eq_ignore_ascii_case(f))),
    }
    let socket = skeleton.attach(&format!("{} at {}", name, at), &own, bone, offset_matrix, &follow);
    let blade = if own.is_empty() { part.as_ref().and_then(|p| blade_of(&p.positions)) } else { None };
    if let Some(part) = part.as_mut() {
        part.ride(socket + 1, socket);
    }
    Ok((part, Some(Hung { at: at.to_string(), name, docs, skeleton: own, first: socket + 1, blade })))
}

/// What each monster carries, by the objects it is drawn with, lower case: the first variety drawn with an object that carries anything, and every variety's action files.
pub fn carried_items(source: &dyn crate::dat::relational::FileSource, schema: &crate::dat::schema::Schema, is_poe2: bool) -> HashMap<String, Carried> {
    let tables = crate::dat::relational::RelationalReader::new(source, schema, is_poe2);
    let (Some(varieties), Some(visuals)) = (tables.table("MonsterVarieties"), tables.table("ItemVisualIdentity")) else { return HashMap::new() };
    if varieties.fit.is_broken() || visuals.fit.is_broken() {
        return HashMap::new();
    }
    let reader = crate::monsters::ItemReader::new(&varieties, &visuals);
    let mut out: HashMap<String, Carried> = HashMap::new();
    for row in varieties.rows() {
        let items = reader.items(row);
        let acts = row.list_str("ACTFiles");
        if items.is_empty() && acts.is_empty() {
            continue;
        }
        for object in row.list_str("AOFiles") {
            let known = out.entry(object.to_ascii_lowercase()).or_default();
            if known.variety.is_none() && !items.is_empty() {
                (known.variety, known.items) = (Some(row.id().to_string()), items.clone());
            }
            for act in &acts {
                if !known.acts.iter().any(|a| a.eq_ignore_ascii_case(act)) {
                    known.acts.push(act.to_string());
                }
            }
        }
    }
    out
}

fn read_mesh(path: &str, loader: &mut Loader<'_>) -> Result<MeshData, String> {
    read_fixed(path, loader).map(|(mesh, _)| mesh)
}

/// A mesh with the points it names, which only a `.fmt` does.
fn read_fixed(path: &str, loader: &mut Loader<'_>) -> Result<(MeshData, Points), String> {
    let bytes = loader(path).ok_or_else(|| "not in the index".to_string())?;
    let model = crate::parsers::model::parse_model(path, &bytes)?;
    let points = match &model {
        crate::parsers::model::ModelFile::Fmt(fmt) => fmt.points(),
        _ => Points::new(),
    };
    crate::ui::mesh_preview::extract(&model).map(|mesh| (mesh, points)).ok_or_else(|| "has no vertices".to_string())
}

fn read_skin(path: &str, loader: &mut Loader<'_>) -> Result<MeshData, String> {
    let bytes = loader(path).ok_or_else(|| "not in the index".to_string())?;
    let sm = crate::parsers::sm::parse(&crate::parsers::utils::decode_text_lossy(&bytes))?;
    let smd = links::normalize(&sm.smd_file);
    let mut mesh = read_mesh(&smd, loader).map_err(|e| format!("{} {}", smd, e))?;
    mesh.set_materials(sm.materials.iter().map(|m| (m.mat_file.as_deref(), m.shape_count as usize)));
    Ok(mesh)
}

fn read_skeleton(path: &str, loader: &mut Loader<'_>) -> Result<Skeleton, String> {
    let bytes = loader(path).ok_or_else(|| "not in the index".to_string())?;
    match crate::parsers::model::parse_model(path, &bytes)? {
        crate::parsers::model::ModelFile::Ast(ast) => Ok(Skeleton::from_ast(&ast)),
        _ => Err("is not a skeleton".to_string()),
    }
}

fn bounds(points: &[[f32; 3]]) -> Option<([f32; 3], [f32; 3])> {
    let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for p in points {
        for k in 0..3 {
            low[k] = low[k].min(p[k]);
            high[k] = high[k].max(p[k]);
        }
    }
    low[0].is_finite().then_some((low, high))
}

fn bone_links(skeleton: &Skeleton) -> Vec<(usize, usize)> {
    skeleton.parents.iter().enumerate().filter_map(|(child, parent)| parent.map(|p| (p, child))).collect()
}

/// At most this many skeletons are read for the clips timelines name and the object lacks.
const MAX_TIMELINE_RIGS: usize = 24;

/// The clips the object plays with a timeline, each with its timeline, from the action files of its monster varieties, else from the `.act` beside it of the same name.
///
/// A clip the object's own skeleton lacks is taken from the skeleton the timeline names, the same rig with the clips that go with it.
/// The action files that say what the object at `path` plays: its monster varieties', else the `.act` beside it of the same name.
fn action_files(path: &str, carried: Option<&Carried>) -> Vec<String> {
    let mut acts: Vec<String> = carried.map(|c| c.acts.clone()).unwrap_or_default();
    if acts.is_empty() {
        if let Some((stem, _)) = path.rsplit_once('.') {
            acts.push(format!("{}.act", stem));
        }
    }
    acts
}

fn timelines(path: &str, carried: Option<&Carried>, skeleton: &mut Skeleton, sources: &mut Vec<Source>, loader: &mut Loader<'_>) -> Vec<(String, std::sync::Arc<Timeline>)> {
    let acts = action_files(path, carried);
    let named = crate::ui::effects::timeline::clips_with_timelines(&acts, loader);
    let has = |skeleton: &Skeleton, pattern: &str| skeleton.clips.iter().any(|c| crate::ui::effects::matches(pattern, &c.name));
    let mut read: Vec<(String, Option<std::sync::Arc<Timeline>>)> = Vec::new();
    let mut rigs: Vec<String> = Vec::new();
    for (pattern, file) in &named {
        let file = links::normalize(file);
        let at = match read.iter().position(|(f, _)| f.eq_ignore_ascii_case(&file)) {
            Some(at) => at,
            None => {
                let timeline = Timeline::read(&file, loader).map(std::sync::Arc::new);
                sources.push(Source { role: "timeline", path: file.clone(), problem: timeline.is_none().then(|| "could not be read".to_string()) });
                read.push((file, timeline));
                read.len() - 1
            }
        };
        let Some(rig) = read[at].1.as_ref().and_then(|t| t.skeleton.clone()) else { continue };
        if has(skeleton, pattern) || rigs.len() >= MAX_TIMELINE_RIGS || rigs.iter().any(|r| r.eq_ignore_ascii_case(&rig)) {
            continue;
        }
        let taken = read_skeleton(&rig, loader).map(|other| skeleton.borrow_clips(&other));
        sources.push(Source { role: "timeline clips", path: rig.clone(), problem: taken.err() });
        rigs.push(rig);
    }
    // A clip the timeline views as another is that other clip under the name the action plays.
    for (pattern, file) in &named {
        let Some(timeline) = read.iter().find(|(f, _)| f.eq_ignore_ascii_case(&links::normalize(file))).and_then(|(_, t)| t.as_ref()) else { continue };
        if let Some(of) = timeline.viewed(pattern).filter(|_| !pattern.contains('*')) {
            skeleton.alias_clip(pattern, of);
        }
    }
    // A clip plays the first timeline that names it: a stance for one item or skill names it again with its own.
    let mut out: Vec<(String, std::sync::Arc<Timeline>)> = Vec::new();
    for (pattern, file) in &named {
        let Some(timeline) = read.iter().find(|(f, _)| f.eq_ignore_ascii_case(&links::normalize(file))).and_then(|(_, t)| t.clone()) else { continue };
        for clip in skeleton.clips.iter().filter(|c| crate::ui::effects::matches(pattern, &c.name)) {
            if !out.iter().any(|(c, _)| c.eq_ignore_ascii_case(&clip.name)) {
                out.push((clip.name.clone(), timeline.clone()));
            }
        }
    }
    out
}

/// The bone a still model hangs things from: one, at its origin, named as the files name the origin.
pub(crate) fn still_skeleton() -> Skeleton {
    let mut skeleton = Skeleton::default();
    skeleton.attach("<root>", &Skeleton::default(), None, IDENTITY, &[]);
    skeleton
}

impl AnimatedObject {
    /// The object at `path` as the client would draw it, holding what its files and its monster variety hang on it; `None` when it names no skeleton and no mesh.
    pub fn load_carrying(path: &str, carried: Option<&Carried>, loader: &mut Loader<'_>) -> Option<Self> {
        let (recipe, docs) = recipe(path, loader);
        if recipe.is_empty() {
            return None;
        }
        let mut sources = Vec::new();
        let mut skeleton = recipe.skeleton.as_ref().and_then(|p| {
            let path = links::normalize(p);
            let read = read_skeleton(&path, loader);
            sources.push(Source { role: "skeleton", path, problem: read.as_ref().err().cloned() });
            read.ok()
        });
        let (mut mesh, hidden, points) = assemble(&recipe, &mut sources, loader);
        // A still model has no skeleton, so what it holds and the effects on its points hang from a bone of its own at its origin.
        let stand_in = skeleton.is_none() && mesh.as_ref().is_some_and(|m| !m.is_skinned());
        if stand_in {
            skeleton = Some(still_skeleton());
        }
        if let (Some(mesh), Some(skeleton)) = (&mesh, &skeleton) {
            if let Some(bone) = mesh.highest_bone().filter(|b| *b as usize >= skeleton.len()) {
                if let Some(source) = sources.iter_mut().find(|s| s.role == "skeleton") {
                    source.problem = Some(format!("has {} bones, and the mesh names bone {}", skeleton.len(), bone));
                }
            }
        }
        let mut hung = Vec::new();
        if let Some(skeleton) = skeleton.as_mut() {
            let attached = recipe.attached.iter().map(|(at, item)| ("attached", at.clone(), item.clone()));
            let items = carried.into_iter().flat_map(|c| c.items.iter().cloned());
            for (role, at, item) in attached.chain(items) {
                let item = links::normalize(&item);
                match hang(skeleton, &recipe.sockets, &at, &item, loader) {
                    Err(problem) => sources.push(Source { role, path: item, problem: Some(problem) }),
                    Ok((part, object)) => {
                        sources.push(Source { role, path: item, problem: None });
                        hung.extend(object);
                        match (&mut mesh, part) {
                            (Some(whole), Some(part)) => whole.append(part),
                            (None, part) => mesh = part,
                            _ => {}
                        }
                    }
                }
            }
        }
        let timelines = skeleton.as_mut().map(|s| timelines(path, carried, s, &mut sources, loader)).unwrap_or_default();
        let links = skeleton.as_ref().map(bone_links).unwrap_or_default();
        let held: Vec<Held> = hung.iter().map(|h| Held { at: h.at.clone(), name: h.name.clone(), docs: &h.docs, skeleton: &h.skeleton, first: h.first, blade: h.blade }).collect();
        let effects = skeleton.as_ref().map(|s| Effects::load(&docs, &timelines, s, &held, &points, loader)).filter(|e| !e.is_empty());
        let rest = match (&mesh, &skeleton) {
            (Some(m), Some(s)) if m.is_skinned() => bounds(&m.posed(&s.skinning(&s.bind)).positions),
            (Some(m), _) => Some((m.min, m.max)),
            _ => None,
        };
        let actions = if skeleton.is_some() { crate::ui::effects::timeline::action_clips(&action_files(path, carried), loader) } else { Vec::new() };
        Some(Self { sources, skeleton, stand_in, mesh, hidden: (recipe.hide, hidden), links, effects, variety: carried.and_then(|c| c.variety.clone()), rest, actions })
    }

    /// A bare skeleton, played on its bones.
    pub fn from_skeleton(path: &str, ast: &crate::parsers::model::ast::AstFile) -> Self {
        let skeleton = Skeleton::from_ast(ast);
        let links = bone_links(&skeleton);
        Self { sources: vec![Source { role: "skeleton", path: path.to_string(), problem: None }], skeleton: Some(skeleton), stand_in: false, mesh: None, hidden: (Vec::new(), 0), links, effects: None, variety: None, rest: None, actions: Vec::new() }
    }
}

/// A moment of an animation, worked out once and kept while it is on screen.
struct Frame {
    key: (Option<usize>, u32),
    pose: Option<Pose>,
    joints: Vec<[f32; 3]>,
    version: u64,
}

pub struct AnimationState {
    pub clip: Option<usize>,
    /// Seconds into the clip.
    pub time: f32,
    pub playing: bool,
    pub speed: f32,
    pub looping: bool,
    pub filter: String,
    pub effects: bool,
    picked: bool,
    frame: Option<Frame>,
    frames_made: u64,
    /// Times the clip has wrapped, so effects carry on across a loop.
    laps: i64,
    poses: Poses,
    weather: Option<(std::sync::Arc<Effects>,std::sync::Arc<Effects>)>,
    effect_frame: Option<(Clock, sim::Frame, Option<crate::ui::effects::pool::Frame>)>,
    /// The particles the graphics card keeps from frame to frame, when it flies them.
    pool: Option<crate::ui::effects::pool::Pool>,
    /// The box the camera frames: the bind pose and the clip's first pose together, since some objects are posed far from where they are modelled.
    view: Option<([f32; 3], [f32; 3])>,
}

impl Default for AnimationState {
    fn default() -> Self {
        Self {
            clip: None,
            time: 0.0,
            playing: true,
            speed: 1.0,
            looping: true,
            filter: String::new(),
            effects: true,
            picked: false,
            frame: None,
            frames_made: 0,
            laps: 0,
            poses: Poses::default(),
            weather: None,
            effect_frame: None,
            pool: None,
            view: None,
        }
    }
}

impl AnimationState {
    /// Plays from its start the first of the object's clips that the first of the actions it can plays, and says which action and clip; `None` when the action files name no such clip or the skeleton has none of them.
    pub fn play_action(&mut self, object: &AnimatedObject, actions: &[String]) -> Option<(String, String)> {
        let skeleton = object.skeleton.as_ref()?;
        let (action, clip) = actions.iter().find_map(|action| {
            let (_, patterns) = object.actions.iter().find(|(a, _)| a.eq_ignore_ascii_case(action))?;
            let clip = patterns.iter().find_map(|p| skeleton.clips.iter().position(|c| c.base.is_none() && crate::ui::effects::matches(p, &c.name)))?;
            Some((action.clone(), clip))
        })?;
        self.picked = true;
        self.pick(Some(clip));
        self.playing = true;
        Some((action, skeleton.clips[clip].name.clone()))
    }

    fn pick(&mut self, clip: Option<usize>) {
        self.clip = clip;
        self.time = 0.0;
        self.laps = 0;
        self.view = None;
    }
}

/// The clip to start on: an idle if there is one, else something that moves on the spot, else the first.
fn first_clip(skeleton: &Skeleton) -> Option<usize> {
    let named = |words: &[&str]| skeleton.clips.iter().position(|c| words.iter().any(|w| c.name.to_ascii_lowercase().contains(w)) && c.base.is_none());
    named(&["idle"]).or_else(|| named(&["walk", "run"])).or_else(|| (!skeleton.clips.is_empty()).then_some(0))
}

pub struct AnimatedObjectViewer;

/// The groups the files a model is built from are listed under, and whether each starts open.
const SOURCE_GROUPS: [(&str, bool); 3] = [("Model", true), ("Attached & held", true), ("Timelines", false)];

/// The group a source's role is listed under: the timelines its clips come from, what hangs on it, and the rest.
fn source_group(role: &str) -> &'static str {
    match role {
        "timeline" | "timeline clips" => "Timelines",
        "attached" | "main hand" | "off hand" | "bow hand" | "back" | "helmet" => "Attached & held",
        _ => "Model",
    }
}

impl AnimatedObjectViewer {
    /// Returns a path when a link is clicked.
    #[allow(clippy::too_many_arguments)]
    pub fn show(ui: &mut egui::Ui, id: u64, object: &AnimatedObject, anim: &mut AnimationState, preview: &mut MeshPreviewState, materials: &Materials, wanted: &mut Vec<String>) -> Option<String> {
        Self::show_lit(ui, id, object, anim, preview, materials, wanted, None)
    }

    /// As [`Self::show`], lit by an area's `.env` when one is given and the view's Env toggle is on.
    #[allow(clippy::too_many_arguments)]
    pub fn show_lit(ui: &mut egui::Ui, id: u64, object: &AnimatedObject, anim: &mut AnimationState, preview: &mut MeshPreviewState, materials: &Materials, wanted: &mut Vec<String>, lighting: Option<&std::sync::Arc<crate::ui::mesh_preview::lighting::Lighting>>) -> Option<String> {
        let mut opened = None;
        if let (false, Some(skeleton)) = (anim.picked, &object.skeleton) {
            anim.picked = true;
            anim.clip = first_clip(skeleton);
        }
        let on_card = MeshPreview::draws_on_card(ui.ctx(), preview);
        egui::Panel::left(egui::Id::unique(("anim_details", id))).resizable(true).default_size(300.0).show(ui, |ui| {
            Self::details(ui, id, object, anim, on_card, &mut opened);
        });
        if let Some(skeleton) = object.skeleton.as_ref().filter(|_| !object.stand_in) {
            egui::Panel::bottom(egui::Id::unique(("anim_transport", id))).show(ui, |ui| {
                Self::transport(ui, skeleton, anim);
            });
            Self::advance(ui, skeleton, anim);
        }

        let skeleton_mesh;
        let mesh = match (&object.mesh, &object.skeleton) {
            (Some(mesh), _) => mesh,
            (None, Some(skeleton)) => {
                skeleton_mesh = MeshData::bones(skeleton.bind.iter().map(|m| [m[3][0], m[3][1], m[3][2]]).collect(), object.links.clone());
                &skeleton_mesh
            }
            (None, None) => {
                ui.label(RichText::new("Nothing to draw.").weak());
                return opened;
            }
        };
        let weather = lighting.filter(|_| preview.env && preview.z_up).and_then(|l| l.weather.as_ref());
        if anim.weather.as_ref().map(|(key,_)| std::sync::Arc::as_ptr(key)) != weather.map(std::sync::Arc::as_ptr) {
            anim.weather = weather.map(|fx| {
                let combined = object.effects.as_ref().map_or_else(|| fx.clone(), |obj| std::sync::Arc::new(obj.with_weather(fx)));
                (fx.clone(),combined)
            });
            anim.pool = None;
            anim.effect_frame = None;
        }
        let combined = anim.weather.as_ref().map(|(_,fx)| fx.clone());
        let active = combined.as_deref().or(object.effects.as_ref());
        if let Some(skeleton) = &object.skeleton {
            Self::refresh(skeleton, object.mesh.as_ref(), object.rest, anim);
            Self::refresh_effects(ui, skeleton, active, anim);
        }
        let motion = anim.frame.as_ref().map(|frame| Motion {
            pose: frame.pose.as_ref(),
            joints: &frame.joints,
            links: &object.links,
            version: frame.version,
            effects: active.zip(anim.effect_frame.as_ref()).map(|(effects, (_, frame, pool))| Shown { frame, looks: &effects.looks, meshes: &effects.meshes, pool: pool.as_ref() }),
            bounds: anim.view,
        });
        let room = crate::ui::mesh_preview::Room { lighting, ..Default::default() };
        MeshPreview::show_posed_in(ui, id, mesh, motion.as_ref(), &room, preview, materials, wanted);
        opened
    }

    /// The pose on screen, made again only when the clip or the frame changes.
    fn refresh(skeleton: &Skeleton, mesh: Option<&MeshData>, rest: Option<([f32; 3], [f32; 3])>, anim: &mut AnimationState) {
        let at = anim.clip.and_then(|c| skeleton.clips.get(c)).map_or(0.0, |c| anim.time * c.fps);
        let key = (anim.clip, at.to_bits());
        if anim.frame.as_ref().is_none_or(|f| f.key != key) {
            let world = skeleton.pose(anim.clip, at);
            let pose = mesh.filter(|m| m.is_skinned()).map(|_| Pose::new(skeleton.skinning(&world)));
            let joints: Vec<[f32; 3]> = world.iter().map(|m| [m[3][0], m[3][1], m[3][2]]).collect();
            if anim.view.is_none() {
                let (mut low, mut high) = rest.unwrap_or(([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]));
                let posed = mesh.zip(pose.as_ref()).map(|(mesh, pose)| &pose.vertices(mesh).positions[..]);
                for p in posed.unwrap_or(&joints[..]) {
                    for k in 0..3 {
                        low[k] = low[k].min(p[k]);
                        high[k] = high[k].max(p[k]);
                    }
                }
                anim.view = low[0].is_finite().then_some((low, high));
            }
            anim.frames_made += 1;
            anim.frame = Some(Frame { key, pose, joints, version: anim.frames_made });
        }
    }

    /// The effects at this moment; in the bind pose, where nothing plays, they run on the clock.
    fn refresh_effects(ui: &egui::Ui, skeleton: &Skeleton, effects: Option<&Effects>, anim: &mut AnimationState) {
        let Some(effects) = effects.filter(|_| anim.effects) else {
            anim.effect_frame = None;
            return;
        };
        let clock = match anim.clip.and_then(|c| skeleton.clips.get(c)) {
            Some(clip) => Clock { clip: anim.clip, length: clip.seconds(), looping: anim.looping, now: anim.laps as f64 * clip.seconds() as f64 + anim.time as f64 },
            None => {
                ui.ctx().request_repaint();
                Clock { clip: None, length: 0.0, looping: false, now: ui.input(|i| i.time) }
            }
        };
        if anim.effect_frame.as_ref().is_none_or(|(known, ..)| *known != clock) {
            // The card keeps the particles it can from frame to frame; the rest are worked out afresh each frame.
            if !MeshPreview::flies(ui.ctx()) {
                anim.pool = None;
            } else if anim.pool.as_ref().is_none_or(|p| !p.is_for(effects)) {
                anim.pool = Some(crate::ui::effects::pool::Pool::new(effects)).filter(|p| !p.is_empty());
            }
            let started = std::time::Instant::now();
            let kept = anim.pool.as_ref().map_or(&[][..], |p| &p.kept[..]);
            let frame = sim::frame_without(effects, skeleton, &clock, &mut anim.poses, kept);
            let pooled = anim.pool.as_mut().map(|p| p.update(effects, skeleton, &clock, &mut anim.poses));
            MeshPreview::note(ui.ctx(), "effects simulate", started.elapsed().as_secs_f64() * 1000.0);
            anim.effect_frame = Some((clock, frame, pooled));
        }
    }

    fn advance(ui: &egui::Ui, skeleton: &Skeleton, anim: &mut AnimationState) {
        let Some(clip) = anim.clip.and_then(|c| skeleton.clips.get(c)) else { return };
        let length = clip.seconds();
        if !anim.playing || length <= 0.0 {
            return;
        }
        anim.time += ui.input(|i| i.stable_dt).min(0.1) * anim.speed;
        if anim.time > length {
            if anim.looping {
                anim.laps += (anim.time / length).floor() as i64;
                anim.time %= length;
            } else {
                anim.time = length;
                anim.playing = false;
            }
        }
        ui.ctx().request_repaint();
    }

    fn transport(ui: &mut egui::Ui, skeleton: &Skeleton, anim: &mut AnimationState) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let clip = anim.clip.and_then(|c| skeleton.clips.get(c));
            let length = clip.map_or(0.0, |c| c.seconds());
            ui.add_enabled_ui(clip.is_some(), |ui| {
                let label = if anim.playing { "Pause" } else { "Play" };
                let space = !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Space));
                if ui.add_sized([56.0, 22.0], egui::Button::new(label)).clicked() || space {
                    if !anim.playing && anim.time >= length {
                        anim.time = 0.0;
                    }
                    anim.playing = !anim.playing;
                }
                ui.toggle_value(&mut anim.looping, "Loop");
                egui::ComboBox::from_id_salt("anim_speed").width(64.0).selected_text(format!("{}×", anim.speed)).show_ui(ui, |ui| {
                    for speed in [0.1, 0.25, 0.5, 1.0, 1.5, 2.0] {
                        ui.selectable_value(&mut anim.speed, speed, format!("{}×", speed));
                    }
                });
            });
            let fps = clip.map_or(30.0, |c| c.fps);
            let text = format!("{:.2} / {:.2} s · frame {:.0}", anim.time, length, anim.time * fps);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(text).monospace().weak());
                ui.spacing_mut().slider_width = ui.available_width().max(80.0);
                let slider = ui.add_enabled(clip.is_some(), egui::Slider::new(&mut anim.time, 0.0..=length.max(0.001)).show_value(false));
                if slider.dragged() {
                    anim.playing = false;
                }
            });
        });
        ui.add_space(2.0);
    }

    fn effects(ui: &mut egui::Ui, id: u64, effects: &Effects, anim: &mut AnimationState, on_card: bool, opened: &mut Option<String>) {
        let amber = Color32::from_rgb(245, 158, 11);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong("Effects");
            ui.checkbox(&mut anim.effects, "Show");
            if let Some((_, frame, pool)) = anim.effect_frame.as_ref().filter(|_| anim.effects) {
                let kept: usize = pool.iter().flat_map(|p| &p.runs).map(|r| r.count).sum();
                let text = if kept > 0 { format!("{} particles, {} kept on the card", frame.particles + kept, kept) } else { format!("{} particles", frame.particles) };
                ui.label(RichText::new(text).weak().small());
            }
        });
        if !on_card {
            ui.label(RichText::new("Effects are drawn only with the GPU renderer.").weak().small());
        }
        let drawn = effects.notes.iter().filter(|n| n.drawn > 0).count();
        egui::CollapsingHeader::new(format!("{} of {} effect files drawn", drawn, effects.notes.len())).id_salt(("fx_notes", id)).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(("fx_list", id)).max_height(240.0).show(ui, |ui| {
                for note in &effects.notes {
                    links::maybe_link(ui, &note.path, true, opened);
                    let when = match &note.when {
                        When::Always => "always".to_string(),
                        When::During { clip, start, end: Some(end) } => format!("in {} from {:.2} to {:.2} s", clip, start, end),
                        When::During { clip, start, end: None } => format!("in {} at {:.2} s", clip, start),
                    };
                    let on = if note.on.is_empty() { "its bones" } else { &note.on };
                    ui.label(RichText::new(format!("on {} · {}", on, when)).weak().small());
                    if let Some(problem) = &note.problem {
                        ui.label(RichText::new(format!("It {}.", problem)).small().color(amber));
                    }
                    ui.add_space(2.0);
                }
            });
        });
    }

    fn details(ui: &mut egui::Ui, id: u64, object: &AnimatedObject, anim: &mut AnimationState, on_card: bool, opened: &mut Option<String>) {
        ui.horizontal_wrapped(|ui| {
            if let Some(skeleton) = object.skeleton.as_ref().filter(|_| !object.stand_in) {
                crate::ui::components::badge(ui, &format!("{} bones", skeleton.len()));
                crate::ui::components::badge(ui, &format!("{} animations", skeleton.clips.len()));
            }
            if let Some(mesh) = &object.mesh {
                crate::ui::components::badge(ui, &format!("{} shapes", mesh.shapes.len()));
            }
        });
        ui.add_space(4.0);
        // The files it is built from and its effects scroll in the upper part, so the animations below keep their room.
        let upper = if object.skeleton.is_some() && !object.stand_in { ui.available_height() * 0.45 } else { f32::INFINITY };
        egui::ScrollArea::vertical().id_salt(("anim_sources", id)).max_height(upper).auto_shrink([false, true]).show(ui, |ui| {
            for (group, open) in SOURCE_GROUPS {
                let members: Vec<&Source> = object.sources.iter().filter(|s| source_group(s.role) == group).collect();
                if members.is_empty() {
                    continue;
                }
                let unread = members.iter().filter(|s| s.problem.is_some()).count();
                let title = if unread == 0 { format!("{} ({})", group, members.len()) } else { format!("{} ({} · {} unread)", group, members.len(), unread) };
                egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(("anim_group", id, group)).default_open(open).show(ui, |ui| {
                    for source in members {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(source.role).weak());
                            links::maybe_link(ui, &source.path, true, opened);
                        });
                        if let Some(problem) = &source.problem {
                            ui.colored_label(Color32::from_rgb(245, 158, 11), format!("Could not use it: it {}.", problem));
                        }
                    }
                });
            }
            if let Some(variety) = &object.variety {
                ui.label(RichText::new(format!("Carrying the items of monster variety {}", variety)).weak().small());
            }
            let (names, hidden) = &object.hidden;
            if !names.is_empty() {
                ui.label(RichText::new(format!("{} of {} hidden shapes found in the skins", hidden, names.len())).weak().small()).on_hover_text(names.join("\n"));
            }
            if let (Some(effects), Some(_)) = (&object.effects, &object.skeleton) {
                Self::effects(ui, id, effects, anim, on_card, opened);
            }
        });
        let Some(skeleton) = &object.skeleton else { return };
        if object.stand_in {
            return;
        }
        ui.separator();
        ui.add_space(8.0);
        ui.strong("Animations");
        if skeleton.clips.is_empty() {
            ui.label(RichText::new("The skeleton has none.").weak());
            return;
        }
        ui.add(egui::TextEdit::singleline(&mut anim.filter).hint_text("Filter").desired_width(f32::INFINITY));
        let needle = anim.filter.to_ascii_lowercase();
        let with_effects: Vec<&str> = object.effects.iter().flat_map(|e| &e.notes).filter(|n| n.drawn > 0).filter_map(|n| if let When::During { clip, .. } = &n.when { Some(clip.as_str()) } else { None }).collect();
        egui::ScrollArea::vertical().id_salt(("anim_list", id)).auto_shrink([false, false]).show(ui, |ui| {
            let selected = anim.clip.is_none();
            if ui.selectable_label(selected, RichText::new("Bind pose").italics()).on_hover_text("The pose the mesh was made in").clicked() {
                anim.pick(None);
            }
            for (i, clip) in skeleton.clips.iter().enumerate().filter(|(_, c)| needle.is_empty() || c.name.to_ascii_lowercase().contains(&needle)) {
                let base = clip.base.and_then(|b| skeleton.clips.get(b)).map(|b| format!(" · on {}", b.name)).unwrap_or_default();
                let marked = if with_effects.iter().any(|c| c.eq_ignore_ascii_case(&clip.name)) { " · effects" } else { "" };
                let label = format!("{}  {:.2} s{}{}", clip.name, clip.seconds(), base, marked);
                if ui.selectable_label(anim.clip == Some(i), label).clicked() {
                    anim.pick(Some(i));
                    anim.playing = true;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> ObjectFile {
        object_dsl::parse(text)
    }

    /// Timelines fold away under their own heading, what hangs on the model under another, and the rest is the model.
    #[test]
    fn sources_are_grouped_by_what_they_are() {
        assert_eq!(source_group("timeline clips"), "Timelines");
        assert_eq!(source_group("bow hand"), "Attached & held");
        assert_eq!(source_group("attached"), "Attached & held");
        assert_eq!(source_group("skeleton"), "Model");
        assert!(SOURCE_GROUPS.iter().any(|(g, open)| *g == "Timelines" && !open));
    }

    #[test]
    fn a_blade_runs_from_near_the_grip_to_the_far_end_of_the_longest_side() {
        let cleaver = [[-6.0, -3.0, 20.0], [6.0, 3.0, -100.0]];
        assert_eq!(blade_of(&cleaver), Some([[0.0, 0.0, -40.0], [0.0, 0.0, -100.0]]));
        assert_eq!(blade_of(&[[0.0; 3]]), None);
    }

    #[test]
    fn the_client_block_names_the_skeleton_skins_and_fixed_meshes() {
        let ao = doc("version 3\nextends \"Metadata/Parent\"\nclient\n{\n\tClientAnimationController\n\t{\n\t\tskeleton = \"Art/a/rig.ast\"\n\t\tsocket = Back\n\t}\n\tSkinMesh\n\t{\n\t\tskin = \"Art/a/body.sm\"\n\t\thide_segments = \"LoinA_Shape, LoinB_Shape\"\n\t}\n\tFixedMesh\n\t{\n\t\tfixed_mesh = \"Art/a/club.fmt\"\n\t}\n}\nHull\n{\n}\n");
        let mut recipe = Recipe::default();
        recipe.read(&client_components("Metadata/Monsters/A.ao", &ao));
        assert_eq!(
            recipe,
            Recipe {
                skeleton: Some("Art/a/rig.ast".into()),
                skins: vec!["Art/a/body.sm".into()],
                fixed: vec!["Art/a/club.fmt".into()],
                hide: vec!["LoinA_Shape".into(), "LoinB_Shape".into()],
                sockets: vec![("Back".into(), String::new(), [0.0; 3])],
                ..Recipe::default()
            }
        );
    }

    #[test]
    fn a_file_hangs_objects_on_bones_and_can_take_off_what_its_parent_hung() {
        let parent = doc("AttachedAnimatedObject\n{\n\tattached_object = \"head_jntBnd Metadata/Hair.ao\"\n}\n");
        let child = doc("AttachedAnimatedObject\n{\n\tclear_inherited_attached_objects = true\n\tattached_object = \"<root> Metadata/Cloak.ao\"\n}\n");
        let mut recipe = Recipe::default();
        recipe.read_held(&parent);
        assert_eq!(recipe.attached, vec![("head_jntBnd".to_string(), "Metadata/Hair.ao".to_string())]);
        recipe.read_held(&child);
        assert_eq!(recipe.attached, vec![("<root>".to_string(), "Metadata/Cloak.ao".to_string())]);
    }

    #[test]
    fn a_model_hung_on_a_socket_rides_the_socket() {
        let mut skeleton = Skeleton::default();
        let socket = skeleton.attach("hand", &Skeleton::default(), None, IDENTITY, &[]);
        let sockets = vec![("R_Weapon".to_string(), "hand".to_string(), [0.0, 0.0, -10.0])];
        assert_eq!(place(&skeleton, &sockets, "r_weapon"), Some((Some(socket), [0.0, 0.0, -10.0])));
        assert_eq!(place(&skeleton, &sockets, "<root>"), Some((None, [0.0; 3])));
        assert_eq!(place(&skeleton, &sockets, "L_Weapon"), None);
        let loose = vec![("aux_ground".to_string(), String::new(), [0.0, 20.0, 0.0])];
        assert_eq!(place(&skeleton, &loose, "aux_ground"), Some((None, [0.0, 20.0, 0.0])));
    }

    #[test]
    fn a_child_adds_and_removes_the_skins_its_parent_gave() {
        let parent = doc("client\n{\n\tSkinMesh\n\t{\n\t\tskin = \"Art/body.sm\"\n\t\tskin = \"Art/hair.sm\"\n\t}\n\tClientAnimationController\n\t{\n\t\tskeleton = \"Art/old.ast\"\n\t}\n}\n");
        let child = doc("client\n{\n\tSkinMesh\n\t{\n\t\tremove_skin = \"Art/hair.sm\"\n\t\tskin = \"Art/hat.sm\"\n\t}\n\tClientAnimationController\n\t{\n\t\tskeleton = \"Art/new.ast\"\n\t}\n}\n");
        let mut recipe = Recipe::default();
        recipe.read(&client_components("p.ao", &parent));
        recipe.read(&client_components("c.ao", &child));
        assert_eq!(recipe.skins, vec!["Art/body.sm".to_string(), "Art/hat.sm".to_string()]);
        assert_eq!(recipe.skeleton.as_deref(), Some("Art/new.ast"));
    }

    #[test]
    fn an_aoc_is_client_side_throughout() {
        let aoc = doc("version 2\nSkinMesh\n{\n\tskin = \"Art/x.sm\"\n}\n");
        assert_eq!(client_components("Metadata/X.aoc", &aoc).len(), 1);
        assert!(client_components("Metadata/X.ao", &aoc).is_empty());
    }

    #[test]
    fn ancestors_come_before_the_files_that_extend_them() {
        let files: std::collections::HashMap<&str, &str> = [
            ("Metadata/Child.ao", "extends \"Metadata/Mid\"\n"),
            ("Metadata/Mid.ao", "extends \"Metadata/Parent\"\n"),
            ("Metadata/Parent.ao", "version 3\n"),
        ]
        .into_iter()
        .collect();
        let mut loader = |p: &str| files.get(p).map(|t| t.as_bytes().to_vec());
        let order: Vec<String> = chain("Metadata/Child.ao", &mut loader).into_iter().map(|(p, _)| p).collect();
        assert_eq!(order, vec!["Metadata/Parent.ao", "Metadata/Mid.ao", "Metadata/Child.ao"]);
    }

    /// `cargo test --release animated_objects_real_data -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn animated_objects_real_data() {
        let (reader, index) = crate::parsers::real_source();
        let mut objects: Vec<_> = index.files.values().filter(|f| { let p = f.path.to_ascii_lowercase(); p.starts_with("metadata/monsters/") && p.ends_with(".ao") }).collect();
        objects.sort_by(|a, b| a.path.cmp(&b.path));
        let fetch = |p: &str| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, Some(&reader), None));
        let mut loader = |p: &str| fetch(p);
        let schema: crate::dat::schema::Schema = serde_json::from_str(&std::fs::read_to_string(crate::settings::AppSettings::get_app_data_dir().join("schema.min.json")).expect("schema.min.json (run the app once first)")).unwrap();
        let carried = carried_items(&fetch, &schema, crate::settings::AppSettings::load().game.is_poe2());
        let (mut tried, mut drawn, mut animated, mut holding, mut problems) = (0, 0, 0, 0, Vec::new());
        let mut stretch = Vec::new();
        for f in objects.iter().step_by((objects.len() / 150).max(1)) {
            tried += 1;
            let Some(object) = AnimatedObject::load_carrying(&f.path, carried.get(&f.path.to_ascii_lowercase()), &mut loader) else { continue };
            holding += object.sources.iter().any(|s| matches!(s.role, "attached" | "main hand" | "off hand" | "back" | "helmet") && s.problem.is_none()) as usize;
            problems.extend(object.sources.iter().filter_map(|s| s.problem.as_ref().map(|p| format!("{}: {} {}", f.path, s.path, p))));
            let (Some(mesh), Some(skeleton)) = (&object.mesh, &object.skeleton) else { continue };
            drawn += 1;
            let Some(clip) = first_clip(skeleton) else { continue };
            animated += 1;
            // Rigid parts keep their shape when posed: the share edges stretch by says the bones and the mesh agree.
            let posed = mesh.posed(&skeleton.skinning(&skeleton.pose(Some(clip), skeleton.clips[clip].frames * 0.5)));
            let (mut moved, mut length) = (0.0_f64, 0.0_f64);
            for tri in mesh.indices.chunks(3) {
                for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                    let gap = |p: &[[f32; 3]]| (0..3).map(|k| (p[a as usize][k] - p[b as usize][k]).powi(2)).sum::<f32>().sqrt() as f64;
                    let (before, after) = (gap(&mesh.positions), gap(&posed.positions));
                    moved += (after - before).abs();
                    length += before;
                }
            }
            stretch.push((moved / length.max(1e-9), f.path.clone()));
        }
        stretch.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!("{} objects: {} drawn with a skeleton, {} animated, {} holding something; {} varieties carry items", tried, drawn, animated, holding, carried.values().filter(|c| c.variety.is_some()).count());
        for p in problems.iter().take(10) {
            println!("   problem {}", p);
        }
        for (s, path) in stretch.iter().take(8) {
            println!("   stretch {:.3} {}", s, path);
        }
        let median = stretch.get(stretch.len() / 2).map_or(0.0, |s| s.0);
        println!("median stretch {:.4}", median);
        assert!(drawn * 2 >= tried, "only {} of {} objects drew", drawn, tried);
        // Measured 0.019 on PoE 2; reading rotations the other way round gives 0.089.
        assert!(median < 0.04, "half the posed meshes stretch more than 4%: {:.4}", median);
    }
}
