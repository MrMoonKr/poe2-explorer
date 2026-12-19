use crate::editor::{Editor, Topic};

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    Box::new(Editor::new(context, Topic::Picking))
}

use crate::scene::Scene;
use glam::Vec3;
pub(crate) fn pick(scene: &Scene, origin: Vec3, direction: Vec3) -> Option<usize> {
    scene
        .live()
        .filter_map(|(id, _)| {
            let inverse = scene.world(id)?.inverse();
            let start = inverse.transform_point3(origin);
            let local_ray = inverse.transform_vector3(direction);
            let mut near: f32 = 0.0;
            let mut far = f32::INFINITY;
            for axis in 0..3 {
                if local_ray[axis].abs() < 0.00001 {
                    if start[axis].abs() > 0.5 {
                        return None;
                    }
                    continue;
                }
                let low = (-0.5 - start[axis]) / local_ray[axis];
                let high = (0.5 - start[axis]) / local_ray[axis];
                near = near.max(low.min(high));
                far = far.min(low.max(high));
            }
            (near <= far).then_some((id, near))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}
