use crate::editor::{Editor, Topic};

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    Box::new(Editor::new(context, Topic::Hierarchy))
}

use crate::scene::Scene;
use eframe::egui;
pub(crate) fn node(
    ui: &mut egui::Ui,
    scene: &Scene,
    id: usize,
    selected: &mut Option<usize>,
    reparent: &mut Option<(usize, Option<usize>)>,
) {
    let entity = scene.get(id).unwrap();
    let children: Vec<_> = scene
        .live()
        .filter_map(|(child, e)| (e.parent == Some(id)).then_some(child))
        .collect();
    let label = |ui: &mut egui::Ui| {
        ui.add(
            egui::Button::selectable(*selected == Some(id), &entity.name)
                .sense(egui::Sense::click_and_drag()),
        )
    };
    let response = if children.is_empty() {
        ui.push_id(id, label).inner
    } else {
        egui::CollapsingHeader::new(&entity.name)
            .id_salt(id)
            .default_open(true)
            .show(ui, |ui| {
                id_row(ui, scene, id, selected, reparent);
                for child in children {
                    node(ui, scene, child, selected, reparent);
                }
            })
            .header_response
    };
    entity_response(response, id, selected, reparent);
}

fn id_row(
    ui: &mut egui::Ui,
    scene: &Scene,
    id: usize,
    selected: &mut Option<usize>,
    reparent: &mut Option<(usize, Option<usize>)>,
) {
    let response = ui.add(
        egui::Button::selectable(*selected == Some(id), &scene.get(id).unwrap().name)
            .sense(egui::Sense::click_and_drag()),
    );
    entity_response(response, id, selected, reparent);
}

fn entity_response(
    response: egui::Response,
    id: usize,
    selected: &mut Option<usize>,
    reparent: &mut Option<(usize, Option<usize>)>,
) {
    if response.clicked() {
        *selected = Some(id);
    }
    response.dnd_set_drag_payload(id);
    if let Some(child) = response.dnd_release_payload::<usize>() {
        *reparent = Some((*child, Some(id)));
    }
}
