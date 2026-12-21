//! The game's shader node library (`shaders/renderer/**/*.ffx`): each block is a fragment of HLSL a graph node runs,
//! a block of declarations other blocks include, or an extension point a node reads or writes.
//!
//! ```text
//! FRAGMENT Power
//!     cost: cheap
//!     in float base
//!     in float exp
//!     out float output
//! {{
//!     output = pow(max(abs(base), 1e-7f), exp);
//! }}
//! ```
//!
//! A header line that names a semantic after a colon (`inout SurfaceData surfaceData : surface_data`) is filled by the
//! shader around the graph rather than by a link. An extension point carries its code after a label: `generate:` makes
//! its first value, `write:` hands a written value on, `read:` takes it back. Header lines may sit inside `#ifdef`
//! blocks, which are worked out here against the shader's defines; the code itself keeps its own `#if`s for the
//! compiler.

use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Fragment,
    Declarations,
    ExtensionPoint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    In,
    Out,
    InOut,
}

/// One value a block takes or gives.
#[derive(Debug, Clone, PartialEq)]
pub struct Port {
    pub dir: Dir,
    pub ty: String,
    pub name: String,
    /// What fills it instead of a link: a field of the shader around the graph, or a system value.
    pub semantic: Option<String>,
}

/// A value the block reads from a constant buffer or a bound resource.
#[derive(Debug, Clone, PartialEq)]
pub struct Uniform {
    /// `pass`, `object` or `pipeline` for one the engine sets; `None` for one the node's own parameters set.
    pub scope: Option<String>,
    /// The shaders that bind it (`vs`, `ps`, `cs`, joined by `|`), when only some do.
    pub stages: Option<String>,
    pub ty: String,
    pub name: String,
    /// The default the editor shows, as the last quoted word list on the line (`"0 0"`), when there is one.
    pub default: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Block {
    pub kind: Option<Kind>,
    pub name: String,
    pub file: String,
    pub includes: Vec<String>,
    pub ports: Vec<Port>,
    pub uniforms: Vec<Uniform>,
    /// Values the game drives while it plays (`dynamic float4 GuardSkillData`, `custom dynamic float input`), read
    /// by name in the body.
    pub dynamics: Vec<Uniform>,
    /// Macros the block defines for the whole shader when it is used.
    pub macros: Vec<String>,
    /// The shaders it may run in; empty for any.
    pub vertex: bool,
    pub pixel: bool,
    pub compute: bool,
    pub engine_only: bool,
    /// It changes something past its own outputs, so it runs even when nothing reads them.
    pub side_effects: bool,
    pub default_stage: Option<String>,
    /// An extension point's type.
    pub ty: Option<String>,
    pub group: Option<String>,
    pub generate: Option<String>,
    pub write: Option<String>,
    pub read: Option<String>,
    pub body: String,
}

impl Block {
    /// Whether the block may run in a shader of this kind.
    pub fn runs_in(&self, stage: Shader) -> bool {
        if !self.vertex && !self.pixel && !self.compute {
            return true;
        }
        match stage {
            Shader::Vertex => self.vertex,
            Shader::Pixel => self.pixel,
            Shader::Compute => self.compute,
        }
    }

    pub fn port(&self, name: &str) -> Option<&Port> {
        self.ports.iter().find(|p| p.name == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Shader {
    Vertex,
    Pixel,
    Compute,
}

/// Every block of the library by name. A name may come twice (a declaration and a fragment); the last one read wins
/// within a kind.
#[derive(Debug, Clone, Default)]
pub struct Library {
    pub fragments: HashMap<String, Block>,
    pub declarations: HashMap<String, Block>,
    pub points: HashMap<String, Block>,
}

impl Library {
    /// Reads the blocks of each file, with its header `#if`s worked out against `defines`.
    pub fn parse<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>, defines: &HashSet<String>) -> Self {
        let mut lib = Library::default();
        for (file, text) in files {
            for block in parse_file(file, text, defines) {
                let map = match block.kind {
                    Some(Kind::Fragment) => &mut lib.fragments,
                    Some(Kind::Declarations) => &mut lib.declarations,
                    Some(Kind::ExtensionPoint) => &mut lib.points,
                    None => continue,
                };
                map.insert(block.name.clone(), block);
            }
        }
        lib
    }

    /// The fragment a node of this type runs, or the extension point it writes.
    pub fn node(&self, ty: &str) -> Option<&Block> {
        self.fragments.get(ty).or_else(|| self.points.get(ty))
    }
}

fn kind_of(word: &str) -> Option<Kind> {
    match word {
        "FRAGMENT" => Some(Kind::Fragment),
        "DECLARATIONS" => Some(Kind::Declarations),
        "EXTENSIONPOINT" => Some(Kind::ExtensionPoint),
        _ => None,
    }
}

/// Whether a header `#if` condition holds: `defined(A) && !defined(B)`, `A || B` and the like.
fn holds(cond: &str, defines: &HashSet<String>) -> bool {
    cond.split("||").any(|any| {
        any.split("&&").all(|term| {
            let term = term.trim();
            let (negated, term) = match term.strip_prefix('!') {
                Some(t) => (true, t.trim()),
                None => (false, term),
            };
            let name = term.strip_prefix("defined").map(|t| t.trim().trim_start_matches('(').trim_end_matches(')').trim()).unwrap_or(term);
            let set = match name {
                "0" => false,
                "1" => true,
                _ => defines.contains(name),
            };
            set != negated
        })
    })
}

/// Header-level `#ifdef` state: whether each open block is taken, and whether one of its branches was.
struct Conditions {
    stack: Vec<(bool, bool)>,
}

impl Conditions {
    fn on(&self) -> bool {
        self.stack.iter().all(|(taken, _)| *taken)
    }

    /// Takes a preprocessor line; returns whether it was one.
    fn line(&mut self, line: &str, defines: &HashSet<String>) -> bool {
        let Some(rest) = line.strip_prefix('#') else { return false };
        let rest = rest.trim_start();
        let (word, arg) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let arg = arg.split("//").next().unwrap_or("").trim();
        match word {
            "ifdef" => {
                let t = defines.contains(arg);
                self.stack.push((t, t));
            }
            "ifndef" => {
                let t = !defines.contains(arg);
                self.stack.push((t, t));
            }
            "if" => {
                let t = holds(arg, defines);
                self.stack.push((t, t));
            }
            "elif" => {
                if let Some(top) = self.stack.last_mut() {
                    let t = !top.1 && holds(arg, defines);
                    *top = (t, top.1 || t);
                }
            }
            "else" => {
                if let Some(top) = self.stack.last_mut() {
                    *top = (!top.1, true);
                }
            }
            "endif" => {
                self.stack.pop();
            }
            _ => return false,
        }
        true
    }
}

/// The code between `{{` at `start` and its `}}`, and where the text goes on after it.
fn code_at(text: &str, start: usize) -> (String, usize) {
    let from = start + 2;
    match text[from..].find("}}") {
        Some(end) => (text[from..from + end].to_string(), from + end + 2),
        None => (text[from..].to_string(), text.len()),
    }
}

fn parse_file(file: &str, text: &str, defines: &HashSet<String>) -> Vec<Block> {
    let text = text.replace("\r\n", "\n");
    let mut blocks = Vec::new();
    let mut current: Option<Block> = None;
    // The label (`generate`, `write`, `read`) the next code goes to, and whether the block's body is taken.
    let mut label: Option<String> = None;
    let mut conditions = Conditions { stack: Vec::new() };
    let mut at = 0;
    while at < text.len() {
        let line_end = text[at..].find('\n').map_or(text.len(), |e| at + e);
        let raw = &text[at..line_end];
        let line = raw.trim();
        // A block starts at the left edge.
        let first = line.split_whitespace().next().unwrap_or("");
        if let Some(kind) = kind_of(first).filter(|_| !raw.starts_with(char::is_whitespace)) {
            if let Some(b) = current.take() {
                blocks.push(b);
            }
            let name = line[first.len()..].trim().to_string();
            current = Some(Block { kind: Some(kind), name, file: file.to_string(), ..Block::default() });
            label = None;
            conditions = Conditions { stack: Vec::new() };
            at = line_end + 1;
            continue;
        }
        let Some(block) = current.as_mut() else {
            at = line_end + 1;
            continue;
        };
        // Code: a line holding `{{`, maybe after a label on the same line.
        if let Some(open) = raw.find("{{") {
            let before = raw[..open].trim();
            if let Some(l) = before.strip_suffix(':') {
                label = Some(l.trim().to_string());
            }
            let (code, next) = code_at(&text, at + open);
            if conditions.on() {
                match label.take().as_deref() {
                    Some("generate") => block.generate = Some(code),
                    Some("write") => block.write = Some(code),
                    Some("read") => block.read = Some(code),
                    _ => block.body = code,
                }
            }
            label = None;
            at = next;
            continue;
        }
        at = line_end + 1;
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if conditions.line(line, defines) || !conditions.on() {
            continue;
        }
        let line = line.split("//").next().unwrap_or("").trim();
        if let Some(l) = line.strip_suffix(':') {
            label = Some(l.trim().to_string());
            continue;
        }
        header(block, line);
    }
    if let Some(b) = current.take() {
        blocks.push(b);
    }
    blocks
}

/// The quoted words of a uniform line: its label, least, most and default.
fn quoted(line: &str) -> Vec<String> {
    line.split('"').skip(1).step_by(2).map(str::to_string).collect()
}

fn header(block: &mut Block, line: &str) {
    let mut words = line.split_whitespace();
    let Some(word) = words.next() else { return };
    let rest: Vec<&str> = words.collect();
    match word {
        "include" => block.includes.extend(rest.iter().map(|s| s.to_string())),
        "in" | "out" | "inout" if rest.len() >= 2 => {
            let dir = match word {
                "in" => Dir::In,
                "out" => Dir::Out,
                _ => Dir::InOut,
            };
            let semantic = line.split_once(':').map(|(_, s)| s.trim().trim_end_matches(';').trim().to_string()).filter(|s| !s.is_empty());
            let name = rest[1].trim_end_matches(';').trim_end_matches(':').to_string();
            block.ports.push(Port { dir, ty: rest[0].to_string(), name, semantic });
        }
        "uniform" if !rest.is_empty() => {
            let scoped = matches!(rest[0], "pass" | "object" | "pipeline");
            let (scope, rest) = if scoped { (Some(rest[0].to_string()), &rest[1..]) } else { (None, &rest[..]) };
            // A resource only some shaders bind names them: `cs`, `vs|ps`.
            let stages = rest.first().filter(|w| !w.is_empty() && w.split('|').all(|s| matches!(s, "vs" | "ps" | "cs"))).map(|w| w.to_string());
            let rest = if stages.is_some() { &rest[1..] } else { rest };
            if rest.len() < 2 {
                return;
            }
            let name = rest[1].trim_end_matches(';').to_string();
            let q = quoted(line);
            let default = if q.len() >= 4 { q.last().cloned() } else { None };
            block.uniforms.push(Uniform { scope, stages, ty: rest[0].to_string(), name, default });
        }
        "dynamic" if rest.len() >= 2 => block.dynamics.push(Uniform { scope: None, stages: None, ty: rest[0].to_string(), name: rest[1].to_string(), default: None }),
        "custom" if rest.len() >= 3 => block.dynamics.push(Uniform { scope: Some(rest[0].to_string()), stages: None, ty: rest[1].to_string(), name: rest[2].to_string(), default: None }),
        "macro" => block.macros.extend(rest.iter().map(|s| s.to_string())),
        // A port of one stage: `pixel in float const_val` (utilitynodes.ffx's FieldConstFromInput).
        "vertex" | "pixel" | "compute" if rest.first().is_some_and(|w| matches!(*w, "in" | "out" | "inout")) => {
            header(block, line.trim_start().trim_start_matches(word));
        }
        "vertex" => block.vertex = true,
        "pixel" => block.pixel = true,
        "compute" => block.compute = true,
        "engineonly" => block.engine_only = true,
        "sideeffects" => block.side_effects = true,
        "defaultstage" => block.default_stage = rest.first().map(|s| s.to_string()),
        "type" => block.ty = rest.first().map(|s| s.to_string()),
        "group" => block.group = rest.first().map(|s| s.to_string()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIB: &str = "DECLARATIONS helpers\n\tinclude global\n{{\n\tfloat Twice(float x) { return x * 2.0f; }\n}}\n\nFRAGMENT Power\n\tcost: cheap\n\tin float base\n\tin float exp\n\tout float output\n\n{{\n\toutput = pow(base, exp);\n}}\n\nEXTENSIONPOINT UV\n\tgroup Material\n\tpixel\n\tdefaultstage UVSetup\n\ttype float2\n\tinout SurfaceData surfaceData : surface_data\n\twrite: \n{{ surfaceData.uv = value; }}\n\nEXTENSIONPOINT BlurOffset\n\tpixel\n\ttype float2\n\twrite: {{ e.blur = value; }}\n\tread: {{ value = e.blur; }}\n\nFRAGMENT Ground\n\tpixel\n#ifdef IS_GROUND\n\tinout GroundMaterials g : ground_materials\n#endif\n\tuniform object float4 tint \"x y z w\" \"0 0 0 0\" \"1 1 1 1\" \"1 1 1 1\"\n\tout float connection\n{{\n\tconnection = 0.f;\n}}\n";

    #[test]
    fn a_fragment_reads_its_ports_and_body() {
        let lib = Library::parse([("lib.ffx", LIB)], &HashSet::new());
        let p = &lib.fragments["Power"];
        assert_eq!(p.ports.iter().map(|p| (p.dir, p.name.as_str())).collect::<Vec<_>>(), vec![(Dir::In, "base"), (Dir::In, "exp"), (Dir::Out, "output")]);
        assert!(p.body.contains("pow(base, exp)"));
        assert!(p.runs_in(Shader::Vertex) && p.runs_in(Shader::Pixel));
        assert_eq!(lib.declarations["helpers"].includes, vec!["global"]);
    }

    #[test]
    fn an_extension_point_keeps_its_code_by_label() {
        let lib = Library::parse([("lib.ffx", LIB)], &HashSet::new());
        let uv = &lib.points["UV"];
        assert_eq!(uv.ty.as_deref(), Some("float2"));
        assert_eq!(uv.default_stage.as_deref(), Some("UVSetup"));
        assert_eq!(uv.write.as_deref().map(str::trim), Some("surfaceData.uv = value;"));
        assert_eq!(uv.ports[0].semantic.as_deref(), Some("surface_data"));
        assert!(uv.runs_in(Shader::Pixel) && !uv.runs_in(Shader::Vertex));
        let blur = &lib.points["BlurOffset"];
        assert_eq!(blur.write.as_deref().map(str::trim), Some("e.blur = value;"));
        assert_eq!(blur.read.as_deref().map(str::trim), Some("value = e.blur;"));
    }

    /// utilitynodes.ffx's FieldConstNormFromInput names its input after a stage word.
    #[test]
    fn a_port_after_a_stage_word_is_a_port() {
        let text = "FRAGMENT FieldConstNormFromInput\n\tpixel in float const_val\n\tout normField field\n{{\n\tfield = normField(const_val, 0.0f, 0.0f);\n}}\n";
        let lib = Library::parse([("lib.ffx", text)], &HashSet::new());
        let f = &lib.fragments["FieldConstNormFromInput"];
        assert_eq!(f.ports.iter().map(|p| (p.dir, p.ty.as_str(), p.name.as_str())).collect::<Vec<_>>(), vec![(Dir::In, "float", "const_val"), (Dir::Out, "normField", "field")]);
    }

    #[test]
    fn header_lines_follow_the_defines() {
        let off = Library::parse([("lib.ffx", LIB)], &HashSet::new());
        assert_eq!(off.fragments["Ground"].ports.len(), 1);
        let on = Library::parse([("lib.ffx", LIB)], &HashSet::from(["IS_GROUND".to_string()]));
        assert_eq!(on.fragments["Ground"].ports.len(), 2);
        let tint = &on.fragments["Ground"].uniforms[0];
        assert_eq!((tint.scope.as_deref(), tint.ty.as_str(), tint.name.as_str(), tint.default.as_deref()), (Some("object"), "float4", "tint", Some("1 1 1 1")));
    }

    #[test]
    fn conditions_take_and_or_and_negation() {
        let d = HashSet::from(["A".to_string()]);
        assert!(holds("defined(A)", &d));
        assert!(!holds("defined(A) && defined(B)", &d));
        assert!(holds("defined(B) || defined(A)", &d));
        assert!(holds("!defined(B)", &d));
        assert!(!holds("0", &d));
    }
}
