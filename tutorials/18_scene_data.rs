use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct Entity {
    pub name: String,
    pub parent: Option<usize>,
    pub position: Vec3,
    pub angle: f32,
    pub scale: f32,
    pub color: [f32; 3],
    pub asset: Option<std::path::PathBuf>,
}

impl Entity {
    pub fn new(name: impl Into<String>, position: Vec3, color: [f32; 3]) -> Self {
        Self {
            name: name.into(),
            parent: None,
            position,
            angle: 0.0,
            scale: 1.0,
            color,
            asset: None,
        }
    }

    fn local(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            Vec3::splat(self.scale),
            Quat::from_rotation_y(self.angle),
            self.position,
        )
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Scene {
    // Occupied slots keep their indices when other entities are removed.
    pub entities: Vec<Option<Entity>>,
}

impl Default for Scene {
    fn default() -> Self {
        let root = Entity::new("Root cube", Vec3::new(-0.8, 0., 0.), [0.5, 0.75, 1.]);
        let mut child = Entity::new("Child cube", Vec3::new(1.6, 0.2, 0.), [1., 0.65, 0.3]);
        child.parent = Some(0);
        Self {
            entities: vec![Some(root), Some(child)],
        }
    }
}

impl Scene {
    pub fn get(&self, id: usize) -> Option<&Entity> {
        self.entities.get(id)?.as_ref()
    }
    pub fn get_mut(&mut self, id: usize) -> Option<&mut Entity> {
        self.entities.get_mut(id)?.as_mut()
    }
    pub fn live(&self) -> impl Iterator<Item = (usize, &Entity)> {
        self.entities
            .iter()
            .enumerate()
            .filter_map(|(id, slot)| slot.as_ref().map(|entity| (id, entity)))
    }

    pub fn add(&mut self, entity: Entity) -> usize {
        let id = self.entities.len();
        self.entities.push(Some(entity));
        id
    }

    pub fn remove(&mut self, id: usize) {
        if self.get(id).is_some() {
            self.entities[id] = None;
            for entity in self.entities.iter_mut().flatten() {
                if entity.parent == Some(id) {
                    entity.parent = None;
                }
            }
        }
    }

    pub fn world(&self, id: usize) -> Option<Mat4> {
        let entity = self.get(id)?;
        let mut world = entity.local();
        let mut cursor = entity.parent;
        for _ in 0..self.entities.len() {
            let Some(parent) = cursor else {
                return Some(world);
            };
            let parent = self.get(parent)?;
            world = parent.local() * world;
            cursor = parent.parent;
        }
        None
    }

    pub fn reparent(&mut self, id: usize, parent: Option<usize>) {
        let mut cursor = parent;
        while let Some(ancestor) = cursor {
            if ancestor == id {
                return;
            }
            let Some(entity) = self.get(ancestor) else {
                return;
            };
            cursor = entity.parent;
        }
        if let Some(entity) = self.get_mut(id) {
            entity.parent = parent;
        }
    }

    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
        let scene: Self = ron::from_str(&text).map_err(|error| error.to_string())?;
        if scene.live().any(|(id, entity)| {
            scene.world(id).is_none()
                || !entity.position.is_finite()
                || !entity.angle.is_finite()
                || !entity.scale.is_finite()
                || entity.scale <= 0.0
                || entity.color.iter().any(|value| !value.is_finite())
        }) {
            return Err("Invalid hierarchy or transform".into());
        }
        Ok(scene)
    }

    pub fn save(&self, path: &std::path::Path) -> Result<(), String> {
        let text = ron::ser::to_string_pretty(self, Default::default())
            .map_err(|error| error.to_string())?;
        std::fs::write(path, text).map_err(|error| error.to_string())
    }
}
