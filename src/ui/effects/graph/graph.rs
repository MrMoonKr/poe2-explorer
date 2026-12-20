//! A material's graphs as the game writes them: `.fxgraph` nodes and links, and the `.mat` list of graph instances
//! that chains them, each with its own values for the parameters the graph exposes.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// A node a link names: its type and its number among nodes of that type.
pub type Key = (String, i64);

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub ty: String,
    pub index: i64,
    pub stage: Option<String>,
    /// The node's own values, one for each uniform of its fragment in order.
    pub parameters: Vec<Value>,
    /// The name a material sets this node's values by.
    pub custom: Option<String>,
    /// The value a node of a value the game drives starts at (`custom_dynamic[0].default_parameter`).
    pub dynamic_default: Option<Value>,
}

impl Node {
    pub fn key(&self) -> Key {
        (self.ty.clone(), self.index)
    }

    pub fn is_group(&self) -> bool {
        self.ty == "<Group>"
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct End {
    pub ty: String,
    pub index: i64,
    pub variable: String,
    pub stage: Option<String>,
    pub swizzle: Option<String>,
}

impl End {
    pub fn key(&self) -> Key {
        (self.ty.clone(), self.index)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub src: End,
    pub dst: End,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    /// `Additive`, `Addablend`, `AlphaBlendNoGI`, `Shimmer` and the like, when the graph sets the blend.
    pub blend: Option<String>,
    pub unlit: bool,
    pub lighting_model: Option<String>,
    pub depth_write: Option<bool>,
}

fn string(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

fn end(v: &Value) -> Option<End> {
    Some(End {
        ty: string(v, "type")?,
        index: v.get("index").and_then(Value::as_i64).unwrap_or(0),
        variable: string(v, "variable").unwrap_or_default(),
        stage: string(v, "stage"),
        swizzle: string(v, "swizzle").filter(|s| !s.is_empty()),
    })
}

impl Graph {
    pub fn from_json(doc: &Value) -> Self {
        let nodes = doc.get("nodes").and_then(Value::as_array).into_iter().flatten();
        let nodes = nodes
            .filter_map(|n| {
                Some(Node {
                    ty: string(n, "type")?,
                    index: n.get("index").and_then(Value::as_i64).unwrap_or(0),
                    stage: string(n, "stage"),
                    parameters: n.get("parameters").and_then(Value::as_array).cloned().unwrap_or_default(),
                    custom: string(n, "custom_parameter"),
                    dynamic_default: n.pointer("/custom_dynamic/0/default_parameter").cloned(),
                })
            })
            .collect();
        let links = doc.get("links").and_then(Value::as_array).into_iter().flatten();
        let links = links.filter_map(|l| Some(Link { src: end(l.get("src")?)?, dst: end(l.get("dst")?)? })).collect();
        Graph {
            nodes,
            links,
            blend: string(doc, "overriden_blend_mode"),
            unlit: doc.get("lighting_disabled").and_then(Value::as_bool).unwrap_or(false),
            lighting_model: string(doc, "overriden_lighting_model"),
            depth_write: doc.pointer("/render_state_overwrite/depth_write_enable").and_then(Value::as_bool),
        }
    }

    pub fn node(&self, key: &Key) -> Option<&Node> {
        self.nodes.iter().find(|n| n.ty == key.0 && n.index == key.1)
    }

    /// The link that feeds `variable` of node `key`, if one does.
    pub fn feeding(&self, key: &Key, variable: &str) -> impl Iterator<Item = &Link> {
        let key = key.clone();
        let variable = variable.to_string();
        self.links.iter().filter(move |l| l.dst.ty == key.0 && l.dst.index == key.1 && l.dst.variable == variable)
    }

    /// Where the value a link carries really comes from, looked through any groups, which only pass their slots on,
    /// with the swizzles met on the way: the source end, then the swizzles outermost last.
    pub fn source<'a>(&'a self, link: &'a Link) -> Option<(&'a End, Vec<&'a str>)> {
        let mut at = &link.src;
        let mut swizzles: Vec<&str> = at.swizzle.as_deref().into_iter().collect();
        for _ in 0..64 {
            if at.ty != "<Group>" {
                swizzles.reverse();
                return Some((at, swizzles));
            }
            // A group's slot is fed by the one link that ends on it.
            let inner = self.feeding(&at.key(), &at.variable).next()?;
            at = &inner.src;
            swizzles.extend(at.swizzle.as_deref());
        }
        None
    }
}

/// One graph a material uses, and the values it gives that graph's custom parameters.
#[derive(Debug, Clone)]
pub struct Instance {
    pub parent: String,
    pub graph: Arc<Graph>,
    pub custom: HashMap<String, Vec<Value>>,
}

impl Instance {
    /// The values a node's uniforms take: the material's own for a custom parameter, else the node's.
    pub fn parameters<'a>(&'a self, node: &'a Node) -> &'a [Value] {
        node.custom.as_ref().and_then(|c| self.custom.get(c)).map_or(&node.parameters[..], |v| &v[..])
    }
}

/// A material: its graphs in the order they run, each stage of each one after the stage of the one before.
#[derive(Debug, Clone, Default)]
pub struct Material {
    pub instances: Vec<Instance>,
}

impl Material {
    /// `{"version": 4, "defaultgraph": graph?, "graphinstances": [{"parent", "custom_parameters"}]}`, each parent
    /// read through `graph`. A material's own `defaultgraph` comes first.
    pub fn from_json(doc: &Value, mut graph: impl FnMut(&str) -> Option<Arc<Graph>>) -> Self {
        let mut instances = Vec::new();
        if let Some(own) = doc.get("defaultgraph").filter(|g| g.is_object()) {
            instances.push(Instance { parent: String::new(), graph: Arc::new(Graph::from_json(own)), custom: HashMap::new() });
        }
        for g in doc.get("graphinstances").and_then(Value::as_array).into_iter().flatten() {
            let Some(parent) = g.get("parent").and_then(Value::as_str) else { continue };
            let Some(found) = graph(parent) else { continue };
            let mut custom = HashMap::new();
            for c in g.get("custom_parameters").and_then(Value::as_array).into_iter().flatten() {
                let (Some(name), Some(values)) = (c.get("name").and_then(Value::as_str), c.get("parameters").and_then(Value::as_array)) else { continue };
                custom.insert(name.to_string(), values.clone());
            }
            instances.push(Instance { parent: parent.to_string(), graph: found, custom });
        }
        Material { instances }
    }

    pub fn blend(&self) -> Option<&str> {
        self.instances.iter().rev().find_map(|i| i.graph.blend.as_deref())
    }

    pub fn unlit(&self) -> bool {
        self.instances.iter().any(|i| i.graph.unlit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(json: &str) -> Graph {
        Graph::from_json(&serde_json::from_str(json).unwrap())
    }

    #[test]
    fn a_group_passes_its_slots_on() {
        let g = graph(
            r#"{"nodes": [{"type": "One", "index": 0}, {"type": "<Group>", "index": 0}, {"type": "Negate", "index": 0}, {"type": "UV", "index": 0, "stage": "UVSetup"}],
                "links": [
                  {"src": {"type": "One", "index": 0, "variable": "output", "swizzle": "x"}, "dst": {"type": "<Group>", "index": 0, "variable": "in_a"}},
                  {"src": {"type": "<Group>", "index": 0, "variable": "in_a"}, "dst": {"type": "Negate", "index": 0, "variable": "input"}},
                  {"src": {"type": "Negate", "index": 0, "variable": "output"}, "dst": {"type": "<Group>", "index": 0, "variable": "out_b", "internal": true}},
                  {"src": {"type": "<Group>", "index": 0, "variable": "out_b"}, "dst": {"type": "UV", "index": 0, "variable": "input"}}]}"#,
        );
        let into_uv = g.feeding(&("UV".into(), 0), "input").next().unwrap();
        let (src, swizzles) = g.source(into_uv).unwrap();
        assert_eq!((src.ty.as_str(), src.variable.as_str()), ("Negate", "output"));
        assert!(swizzles.is_empty());
        let into_negate = g.feeding(&("Negate".into(), 0), "input").next().unwrap();
        let (src, swizzles) = g.source(into_negate).unwrap();
        assert_eq!((src.ty.as_str(), swizzles), ("One", vec!["x"]));
        assert_eq!(g.node(&("UV".into(), 0)).unwrap().stage.as_deref(), Some("UVSetup"));
    }

    #[test]
    fn a_material_chains_its_graphs_with_their_own_values() {
        let doc: Value = serde_json::from_str(
            r#"{"version": 4, "graphinstances": [{"parent": "a.fxgraph"}, {"parent": "b.fxgraph", "custom_parameters": [{"name": "Tint", "parameters": [{"value": 2.0}]}]}, {"parent": "gone.fxgraph"}]}"#,
        )
        .unwrap();
        let b = Arc::new(graph(r#"{"nodes": [{"type": "ConstantFloat", "index": 0, "custom_parameter": "Tint", "parameters": [{"value": 1.0}]}, {"type": "ConstantFloat", "index": 1, "parameters": [{"value": 5.0}]}], "overriden_blend_mode": "Additive"}"#));
        let a = Arc::new(graph(r#"{"lighting_disabled": true}"#));
        let m = Material::from_json(&doc, |p| match p {
            "a.fxgraph" => Some(a.clone()),
            "b.fxgraph" => Some(b.clone()),
            _ => None,
        });
        assert_eq!(m.instances.len(), 2);
        assert!(m.unlit());
        assert_eq!(m.blend(), Some("Additive"));
        let i = &m.instances[1];
        assert_eq!(i.parameters(&i.graph.nodes[0])[0]["value"], 2.0);
        assert_eq!(i.parameters(&i.graph.nodes[1])[0]["value"], 5.0);
    }
}
