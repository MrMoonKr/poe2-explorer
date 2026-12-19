use crate::model::{Model, Topic};

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    Box::new(Model::new(context, Topic::Mesh))
}

use crate::gpu::{Mesh, Vertex};
use glam::Vec3;
pub fn import_mesh(path: &std::path::Path) -> Result<Mesh, String> {
    let (document, buffers, _) = gltf::import(path).map_err(|error| error.to_string())?;
    let mut mesh = Mesh {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    for primitive in document.meshes().flat_map(|mesh| mesh.primitives()) {
        if primitive.mode() != gltf::mesh::Mode::Triangles {
            continue;
        }
        let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()].0));
        let Some(positions) = reader.read_positions() else {
            continue;
        };
        let positions: Vec<_> = positions.collect();
        let indices: Vec<_> = reader
            .read_indices()
            .map(|i| i.into_u32().collect())
            .unwrap_or_else(|| (0..positions.len() as u32).collect());
        if indices.len() % 3 != 0
            || indices
                .iter()
                .any(|&index| index as usize >= positions.len())
        {
            return Err("Invalid triangle index buffer".into());
        }
        let normals = reader
            .read_normals()
            .map(|normals| normals.map(Vec3::from_array).collect::<Vec<_>>());
        if normals
            .as_ref()
            .is_some_and(|normals| normals.len() != positions.len())
        {
            return Err("POSITION and NORMAL counts differ".into());
        }
        let mut derived_normals = vec![Vec3::ZERO; positions.len()];
        if normals.is_none() {
            for triangle in indices.chunks_exact(3) {
                let [a, b, c] = [
                    triangle[0] as usize,
                    triangle[1] as usize,
                    triangle[2] as usize,
                ];
                let normal = (Vec3::from_array(positions[b]) - Vec3::from_array(positions[a]))
                    .cross(Vec3::from_array(positions[c]) - Vec3::from_array(positions[a]));
                for index in [a, b, c] {
                    derived_normals[index] += normal;
                }
            }
        }
        let start = mesh.vertices.len() as u32;
        let normals = normals.unwrap_or(derived_normals);
        mesh.vertices.extend(
            positions
                .into_iter()
                .zip(normals)
                .map(|(position, normal)| {
                    Vertex::new(position.into(), normal.try_normalize().unwrap_or(Vec3::Y))
                }),
        );
        mesh.indices
            .extend(indices.iter().map(|index| start + index));
    }
    if mesh.indices.is_empty() {
        return Err("No triangle primitives found".into());
    }
    let (min, max) = mesh.vertices.iter().fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(min, max), vertex| {
            let p = Vec3::from_array(vertex.position);
            (min.min(p), max.max(p))
        },
    );
    let center = (min + max) * 0.5;
    let size = (max - min).max_element().max(0.001);
    for vertex in &mut mesh.vertices {
        vertex.position = ((Vec3::from_array(vertex.position) - center) / size).to_array();
    }
    Ok(mesh)
}
