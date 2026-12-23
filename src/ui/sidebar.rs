use eframe::egui;
use crate::ui::tree_view::{TreeView, TreeViewAction};
use crate::ui::export_window::ExportWindow;
use crate::dat::schema::Schema;

pub struct Sidebar;

impl Sidebar {
    fn hover_icon_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
        let button_size = egui::vec2(24.0, 24.0);
        let (rect, response) = ui.allocate_exact_size(button_size, egui::Sense::click());

        let dark_mode = ui.visuals().dark_mode;
        if response.hovered() {
            let bg_color = if dark_mode {
                egui::Color32::from_rgb(42, 42, 46)
            } else {
                egui::Color32::from_rgb(220, 220, 225)
            };
            ui.painter().rect_filled(
                rect,
                egui::CornerRadius::same(4),
                bg_color,
            );
        }

        let text_color = if response.hovered() {
            if dark_mode {
                egui::Color32::from_rgb(228, 228, 231)
            } else {
                egui::Color32::from_rgb(24, 24, 28)
            }
        } else {
            if dark_mode {
                egui::Color32::from_rgb(161, 161, 170)
            } else {
                egui::Color32::from_rgb(80, 80, 90)
            }
        };

        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(14.0),
            text_color,
        );

        response
    }

    pub fn show(
        ui: &mut egui::Ui,
        expanded: &mut bool,
        tree_view: &mut TreeView,
        selected_file: &mut Option<crate::ui::app::FileSelection>,
        schema: Option<&Schema>,
        reader_available: bool,
        export_window: &mut ExportWindow,
    ) {
        let ctx = &ui.ctx().clone();
        let panel_frame = egui::Frame {
            inner_margin: egui::Margin::same(0),
            fill: ctx.global_style().visuals.panel_fill,
            stroke: egui::Stroke::NONE,
            ..Default::default()
        };

        let panel = egui::Panel::left("tree_panel")
            .resizable(*expanded)
            .frame(panel_frame);

        let panel = if *expanded {
            panel.min_size(240.0).default_size(260.0).max_size((ui.ctx().viewport_rect().width() * 0.6).max(320.0))
        } else {
            panel.exact_size(32.0)
        };

        panel.show(ui, |ui| {
            if *expanded {
                Self::show_expanded(ui, expanded, tree_view, selected_file, schema, reader_available, export_window);
            } else {
                Self::show_collapsed(ui, expanded);
            }
        });
    }

    fn show_expanded(
        ui: &mut egui::Ui,
        expanded: &mut bool,
        tree_view: &mut TreeView,
        selected_file: &mut Option<crate::ui::app::FileSelection>,
        schema: Option<&Schema>,
        reader_available: bool,
        export_window: &mut ExportWindow,
    ) {
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            // Fixed-height header row: 34px, content vertically centered
            let header_w = ui.available_width();
            ui.allocate_ui_with_layout(
                egui::vec2(header_w, 34.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add_space(10.0);
                    let label_color = if ui.visuals().dark_mode {
                        egui::Color32::from_rgb(113, 113, 122)
                    } else {
                        egui::Color32::from_rgb(80, 80, 90)
                    };
                    ui.label(
                        egui::RichText::new("GGPK Content")
                            .monospace()
                            .size(10.5)
                            .color(label_color),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(6.0);
                        if Self::hover_icon_button(ui, "«").on_hover_text("Collapse Sidebar").clicked() {
                            *expanded = false;
                        }
                        if reader_available {
                            ui.add_enabled_ui(tree_view.has_expanded_folders(), |ui| {
                                if Self::hover_icon_button(ui, "\u{229f}").on_hover_text("Collapse all folders").clicked() {
                                    tree_view.collapse_all();
                                }
                            });
                            ui.add_enabled_ui(tree_view.can_locate_open(), |ui| {
                                if Self::hover_icon_button(ui, "\u{25ce}").on_hover_text("Reveal open file in tree").clicked() {
                                    tree_view.locate_open();
                                }
                            });
                        }
                    });
                },
            );
            ui.separator();

            if reader_available {
                // Transparent padding wrapper so tree content has left/right breathing room
                egui::Frame {
                    inner_margin: egui::Margin { left: 6, right: 4, top: 4, bottom: 8 },
                    ..Default::default()
                }
                .show(ui, |ui| {
                    ui.push_id("tree_scroll", |ui| {
                        let action = tree_view.show(ui, selected_file, schema);
                        Self::handle_tree_action(action, export_window);
                    });
                });
            } else {
                 ui.centered_and_justified(|ui| {
                    ui.label("No data loaded");
                 });
            }
        });
    }

    fn show_collapsed(ui: &mut egui::Ui, expanded: &mut bool) {
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            if Self::hover_icon_button(ui, ">")
                .on_hover_text("Expand Sidebar")
                .clicked()
            {
                *expanded = true;
            }
        });
    }

    fn handle_tree_action(action: TreeViewAction, export_window: &mut ExportWindow) {
        match action {
            TreeViewAction::None => {},
            TreeViewAction::Select => {}, 
            TreeViewAction::RequestExport { hashes, immediate_hashes, name, is_folder, settings } => {
                export_window.open_for(&name, is_folder);
                export_window.hashes = hashes;
                export_window.immediate_hashes = immediate_hashes;
                if let Some(s) = settings {
                    export_window.settings = s;
                }
            }
            TreeViewAction::ExtractToCache { hashes } => export_window.cache_request = Some(hashes),
        }
    }
}
