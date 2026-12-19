use crate::editor::{Editor, Topic};

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    Box::new(Editor::new(context, Topic::Serialization))
}
