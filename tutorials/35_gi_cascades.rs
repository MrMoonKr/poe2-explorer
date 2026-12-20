use crate::gi::{GiLab, Stage};

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    Box::new(GiLab::new(context, Stage::Cascades))
}
