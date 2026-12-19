use crate::model::{Model, Topic};

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    Box::new(Model::new(context, Topic::Texture))
}
