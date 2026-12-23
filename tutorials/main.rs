use eframe::egui;

#[path = "01_shared_ui.rs"]
mod basics;
#[path = "17_editor.rs"]
mod editor;
#[path = "33_gi_lab.rs"]
mod gi;
#[path = "04_gpu.rs"]
mod gpu;
#[path = "10_model.rs"]
mod model;
#[path = "18_scene_data.rs"]
mod scene;
#[path = "10_viewport.rs"]
mod viewport;

// Tutorial modules in the order shown by --list.
#[path = "00_winit.rs"]
mod week0;
#[path = "01_app.rs"]
mod week1;
#[path = "02_widgets.rs"]
mod week2;
#[path = "03_render_state.rs"]
mod week3;
#[path = "04_triangle.rs"]
mod week4;
#[path = "05_uniform.rs"]
mod week5;
#[path = "06_input.rs"]
mod week6;
#[path = "07_texture.rs"]
mod week7;
#[path = "08_shader_inspector.rs"]
mod week8;
#[path = "09_coordinates.rs"]
mod week9;
#[path = "10_camera_depth.rs"]
mod week10;
#[path = "11_render_to_texture.rs"]
mod week11;
#[path = "12_grid.rs"]
mod week12;
#[path = "13_mesh.rs"]
mod week13;
#[path = "14_lights.rs"]
mod week14;
#[path = "15_material.rs"]
mod week15;
#[path = "16_model_viewer.rs"]
mod week16;
#[path = "17_docking.rs"]
mod week17;
#[path = "18_scene_graph.rs"]
mod week18;
#[path = "19_hierarchy.rs"]
mod week19;
#[path = "20_inspector.rs"]
mod week20;
#[path = "21_asset_browser.rs"]
mod week21;
#[path = "22_drag_drop.rs"]
mod week22;
#[path = "23_serialization.rs"]
mod week23;
#[path = "24_scene_builder.rs"]
mod week24;
#[path = "25_picking.rs"]
mod week25;
#[path = "26_gizmo.rs"]
mod week26;
#[path = "27_undo_redo.rs"]
mod week27;
#[path = "28_multi_camera.rs"]
mod week28;
#[path = "29_shader_reload.rs"]
mod week29;
#[path = "30_async_console.rs"]
mod week30;
#[path = "31_play_stop.rs"]
mod week31;
#[path = "32_mini_editor.rs"]
mod week32;
#[path = "33_one_bounce.rs"]
mod week33;
#[path = "34_probe_volume.rs"]
mod week34;
#[path = "35_gi_cascades.rs"]
mod week35;

type CreateApp = fn(&eframe::CreationContext<'_>) -> Box<dyn eframe::App>;

// The position in this slice determines the one-based week number.
const LESSONS: &[(&str, CreateApp)] = &[
    ("01 app", week1::create),
    ("02 widgets", week2::create),
    ("03 render_state", week3::create),
    ("04 triangle", week4::create),
    ("05 uniform", week5::create),
    ("06 input", week6::create),
    ("07 texture", week7::create),
    ("08 shader_inspector", week8::create),
    ("09 coordinates", week9::create),
    ("10 camera_depth", week10::create),
    ("11 render_to_texture", week11::create),
    ("12 grid", week12::create),
    ("13 mesh", week13::create),
    ("14 lights", week14::create),
    ("15 material", week15::create),
    ("16 model_viewer", week16::create),
    ("17 docking", week17::create),
    ("18 scene_graph", week18::create),
    ("19 hierarchy", week19::create),
    ("20 inspector", week20::create),
    ("21 asset_browser", week21::create),
    ("22 drag_drop", week22::create),
    ("23 serialization", week23::create),
    ("24 scene_builder", week24::create),
    ("25 picking", week25::create),
    ("26 gizmo", week26::create),
    ("27 undo_redo", week27::create),
    ("28 multi_camera", week28::create),
    ("29 shader_reload", week29::create),
    ("30 async_console", week30::create),
    ("31 play_stop", week31::create),
    ("32 mini_editor", week32::create),
    ("33 one_bounce", week33::create),
    ("34 probe_volume", week34::create),
    ("35 gi_cascades", week35::create),
];

fn main() -> eframe::Result<()> {
    let argument = std::env::args().nth(1).unwrap_or_else(|| "01".into());

    // 00 uses winit directly instead of an eframe app.
    if argument == "00" {
        return Ok(week0::run()?);
    }

    if argument == "--list" {
        println!("00 winit");
        for (title, _) in LESSONS {
            println!("{title}");
        }
        return Ok(());
    }

    let Some((title, create_app)) = find_lesson(&argument) else {
        eprintln!(
            "Select a week from 01 to {:02}, or use --list.",
            LESSONS.len()
        );
        std::process::exit(2);
    };

    run_lesson(title, create_app)
}

fn find_lesson(argument: &str) -> Option<(&'static str, CreateApp)> {
    let week_number = argument.parse::<usize>().ok()?;
    let lesson_index = week_number.checked_sub(1)?;
    LESSONS.get(lesson_index).copied()
}

fn run_lesson(title: &str, create_app: CreateApp) -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default().with_inner_size([1024., 720.]),
        ..Default::default()
    };
    eframe::run_native(
        title,
        options,
        Box::new(move |context| Ok(create_app(context))),
    )
}
