use crate::basics::Lesson;
use eframe::egui;

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    let state = context.wgpu_render_state.as_ref().expect("wgpu backend");
    let adapter = state.adapter.get_info();
    let format = state.target_format;
    let limits = state.device.limits();
    state
        .renderer
        .write()
        .callback_resources
        .insert(adapter.clone());
    Box::new(Lesson(move |ui: &mut egui::Ui| {
        ui.heading("RenderState");
        ui.label(format!("Adapter: {} ({:?})", adapter.name, adapter.backend));
        ui.label(format!("Target: {format:?}"));
        ui.label(format!(
            "Max texture size: {}",
            limits.max_texture_dimension_2d
        ));
    }))
}
